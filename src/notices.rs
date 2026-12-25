//! Results of the operations that a login started, so that nothing is lost when
//! a page is left.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use time::OffsetDateTime;

/// How many results are kept for one login.
const MAX_NOTICES: usize = 100;

/// The outcome of one operation.
#[derive(Clone, Debug)]
pub struct Notice {
    /// When it finished.
    pub time: OffsetDateTime,
    /// What was done to what, and how it ended.
    pub text: String,
    /// Whether it failed.
    pub failed: bool,
    /// Addresses and labels of pages about it.
    pub links: Vec<(String, String)>,
}

/// The latest results of one login, the newest first.
#[derive(Clone, Default)]
pub struct Notices(Arc<Mutex<VecDeque<Notice>>>);

impl Notices {
    fn lock(&self) -> MutexGuard<'_, VecDeque<Notice>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a result, and drops the oldest one if there are too many.
    pub fn push(&self, notice: Notice) {
        let mut notices = self.lock();
        notices.push_front(notice);
        notices.truncate(MAX_NOTICES);
    }

    /// The kept results, the newest first.
    pub fn list(&self) -> Vec<Notice> {
        self.lock().iter().cloned().collect()
    }

    /// Number of kept results.
    pub fn count(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_results_are_kept() {
        let notices = Notices::default();
        for number in 0..=MAX_NOTICES {
            notices.push(Notice {
                time: OffsetDateTime::UNIX_EPOCH,
                text: number.to_string(),
                failed: false,
                links: Vec::new(),
            });
        }
        assert_eq!(notices.count(), MAX_NOTICES);
        assert_eq!(notices.list()[0].text, MAX_NOTICES.to_string());
    }
}
