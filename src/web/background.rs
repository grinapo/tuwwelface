//! Work that has to finish even if nobody waits for it: a change, a login or a
//! logout. It goes on if the browser leaves, and is waited for when the program
//! stops.

use std::future::Future;
use std::mem;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tokio::sync::oneshot;
use tokio::task::{JoinError, JoinSet};
use tracing::{Instrument, Span, error};

/// The running tasks.
#[derive(Default)]
pub(super) struct Background(Mutex<JoinSet<()>>);

fn check(finished: Result<(), JoinError>) {
    if let Err(error) = finished {
        error!(%error, "a task did not finish");
    }
}

impl Background {
    fn tasks(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a task. What it returns arrives in the receiver, which fails if
    /// the task did not finish.
    pub(super) fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let mut tasks = self.tasks();
        while let Some(finished) = tasks.try_join_next() {
            check(finished);
        }
        let task = async move {
            // Nobody may be waiting any more, which is fine.
            let _ = sender.send(work.await);
        };
        // What the task logs belongs to the request that started it.
        tasks.spawn(task.instrument(Span::current()));
        receiver
    }

    /// Waits until no task is running.
    pub(super) async fn finish(&self) {
        loop {
            let mut tasks = mem::take(&mut *self.tasks());
            if tasks.is_empty() {
                return;
            }
            // Dropping the set would cancel its tasks; if the caller gives up,
            // the program ends and they end with it.
            while let Some(finished) = tasks.join_next().await {
                check(finished);
            }
        }
    }
}
