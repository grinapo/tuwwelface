//! One line in the log for each request, and a number that connects it with
//! what is logged while it is answered.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use tracing::{Instrument, debug, info, info_span, warn};

/// Whether pages ask for this by themselves, often and many at a time.
fn is_routine(path: &str) -> bool {
    path == "/status"
        || path.starts_with("/assets/")
        || path.ends_with("/thumbnail")
        || (path.starts_with("/tasks/") && path.ends_with("/state"))
}

/// Logs the request and its status, in a span of its own.
pub(super) async fn log(request: Request, next: Next) -> Response {
    static NUMBER: AtomicU64 = AtomicU64::new(1);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let routine = is_routine(request.uri().path());
    // The query is left out, since it can contain secrets.
    let span = info_span!(
        "request",
        number,
        method = %request.method(),
        path = request.uri().path()
    );
    async move {
        let started = Instant::now();
        let response = next.run(request).await;
        let (status, elapsed) = (response.status().as_u16(), started.elapsed());
        let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        if response.status().is_server_error() {
            warn!(status, ms, "answered");
        } else if routine {
            debug!(status, ms, "answered");
        } else {
            info!(status, ms, "answered");
        }
        response
    }
    .instrument(span)
    .await
}
