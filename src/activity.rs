//! Registry of running operations, so that the user can always see what is
//! being waited for.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The running operations of one login.
#[derive(Clone, Default)]
pub struct Activity(Arc<Mutex<Operations>>);

#[derive(Default)]
struct Operations {
    next: u64,
    running: BTreeMap<u64, (String, Instant)>,
}

/// Marks an operation as running until it is dropped, which also happens when
/// the request is abandoned.
#[must_use]
pub struct Running {
    activity: Activity,
    number: u64,
}

impl Activity {
    fn lock(&self) -> MutexGuard<'_, Operations> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers an operation. `description` says what is done to what.
    pub fn begin(&self, description: &str) -> Running {
        let mut operations = self.lock();
        let number = operations.next;
        operations.next += 1;
        let entry = (description.to_owned(), Instant::now());
        operations.running.insert(number, entry);
        drop(operations);
        Running {
            activity: self.clone(),
            number,
        }
    }

    /// Descriptions and durations of the running operations, oldest first.
    pub fn list(&self) -> Vec<(String, Duration)> {
        let operations = self.lock();
        let entries = operations.running.values();
        entries
            .map(|(description, start)| (description.clone(), start.elapsed()))
            .collect()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.activity.lock().running.remove(&self.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_are_listed_until_dropped() {
        let activity = Activity::default();
        let first = activity.begin("first");
        let second = activity.begin("second");
        let names = || activity.list().into_iter().map(|entry| entry.0);
        assert!(names().eq(["first", "second"]));
        drop(first);
        assert!(names().eq(["second"]));
        drop(second);
        assert!(activity.list().is_empty());
    }
}
