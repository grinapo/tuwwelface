//! Answers of the homeserver kept for a short time, so that going back is fast
//! and shows the same rows as before.
//!
//! Every login has its own cache. What one administrator was allowed to see is
//! never shown to another one.

use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use time::OffsetDateTime;
use tracing::debug;

use crate::tuwunel::Answer;

/// How long an answer is used.
const LIFETIME: Duration = Duration::from_secs(5 * 60);
/// Largest total size of the answers of one login, as received. The decoded
/// values take more memory than that.
const MAX_SIZE: usize = 64 * 1024 * 1024;

/// An answer and the time at which it was received.
pub struct Cached<T> {
    /// The answer.
    pub value: Arc<T>,
    /// Time of the answer.
    pub time: OffsetDateTime,
}

/// How often the cache was cleared, at the time a request was started.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Generation(u64);

/// The answers kept for one login.
pub struct Cache {
    store: Mutex<Store>,
    lifetime: Duration,
    max_size: usize,
}

#[derive(Default)]
struct Store {
    /// Oldest first. All have the same lifetime, so they also expire in this
    /// order.
    entries: VecDeque<Entry>,
    cleared: u64,
}

struct Entry {
    key: String,
    value: Arc<dyn Any + Send + Sync>,
    size: usize,
    stored: Instant,
    time: OffsetDateTime,
}

impl Default for Cache {
    fn default() -> Self {
        Self::new(LIFETIME, MAX_SIZE)
    }
}

impl Cache {
    fn new(lifetime: Duration, max_size: usize) -> Self {
        Self {
            store: Mutex::default(),
            lifetime,
            max_size,
        }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// To be read before asking the homeserver, and passed to [`Self::put`].
    pub fn generation(&self) -> Generation {
        Generation(self.store().cleared)
    }

    /// The answer stored under `key`, unless it is too old or of another type.
    pub fn get<T: Send + Sync + 'static>(&self, key: &str) -> Option<Cached<T>> {
        let found = self.find(key);
        debug!(
            key = loggable(key),
            hit = found.is_some(),
            "cache looked up"
        );
        found
    }

    fn find<T: Send + Sync + 'static>(&self, key: &str) -> Option<Cached<T>> {
        let store = self.store();
        let entry = store.entries.iter().find(|entry| entry.key == key)?;
        if entry.stored.elapsed() >= self.lifetime {
            return None;
        }
        Some(Cached {
            value: entry.value.clone().downcast().ok()?,
            time: entry.time,
        })
    }

    /// Stores an answer in place of an earlier one with the same key, and
    /// returns it. The oldest answers are dropped if the space is needed.
    ///
    /// `since` is the [`Self::generation`] from before the request. If the
    /// cache was cleared after that, the answer may be older than a change, and
    /// is not stored.
    pub fn put<T: Send + Sync + 'static>(
        &self,
        since: Generation,
        key: String,
        answer: Answer<T>,
    ) -> Arc<T> {
        let value = Arc::new(answer.value);
        let mut store = self.store();
        if since.0 != store.cleared {
            debug!(
                key = loggable(&key),
                "answer not stored, as it may be outdated"
            );
            return value;
        }
        debug!(key = loggable(&key), size = answer.size, "answer stored");
        let entries = &mut store.entries;
        entries.retain(|entry| entry.key != key);
        entries.push_back(Entry {
            key,
            value: value.clone(),
            size: answer.size,
            stored: Instant::now(),
            time: OffsetDateTime::now_utc(),
        });
        let mut size: usize = entries.iter().map(|entry| entry.size).sum();
        while size > self.max_size
            && let Some(oldest) = entries.pop_front()
        {
            size -= oldest.size;
            debug!(
                key = loggable(&oldest.key),
                size = oldest.size,
                "answer dropped to make room"
            );
        }
        value
    }

    /// Drops everything, including the answers that are still on their way.
    pub fn clear(&self) {
        let mut store = self.store();
        debug!(dropped = store.entries.len(), "cache cleared");
        store.entries.clear();
        store.cleared += 1;
    }

    /// Frees the memory of answers that are too old. To be called regularly.
    pub fn remove_expired(&self) {
        self.store()
            .entries
            .retain(|entry| entry.stored.elapsed() < self.lifetime);
    }
}

/// A key without the parameters of its request, which can hold what was
/// searched for.
fn loggable(key: &str) -> &str {
    key.split_once(" {").map_or(key, |(start, _)| start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(value: u32, size: usize) -> Answer<u32> {
        Answer { value, size }
    }

    fn put(cache: &Cache, key: &str, answer: Answer<u32>) -> u32 {
        *cache.put(cache.generation(), key.to_owned(), answer)
    }

    fn value(cache: &Cache, key: &str) -> Option<u32> {
        cache.get::<u32>(key).map(|cached| *cached.value)
    }

    #[test]
    fn answers_are_replaced_and_cleared() {
        let cache = Cache::default();
        assert_eq!(value(&cache, "a"), None);
        put(&cache, "a", answer(1, 1));
        assert_eq!(put(&cache, "a", answer(2, 1)), 2);
        assert_eq!(value(&cache, "a"), Some(2));
        assert_eq!(cache.store().entries.len(), 1);
        assert!(cache.get::<String>("a").is_none(), "wrong type");
        cache.clear();
        assert_eq!(value(&cache, "a"), None);
    }

    #[test]
    fn answers_requested_before_clearing_are_not_stored() {
        let cache = Cache::default();
        let before = cache.generation();
        cache.clear();
        assert_eq!(*cache.put(before, "a".to_owned(), answer(1, 1)), 1);
        assert_eq!(value(&cache, "a"), None);
    }

    #[test]
    fn the_oldest_answers_are_dropped_first() {
        let cache = Cache::new(LIFETIME, 10);
        for (number, key) in (0..).zip(["a", "b", "c"]) {
            put(&cache, key, answer(number, 4));
        }
        assert_eq!(
            ["a", "b", "c"].map(|key| value(&cache, key)),
            [None, Some(1), Some(2)]
        );
        // Too large to keep, but still returned to the caller.
        assert_eq!(put(&cache, "d", answer(3, 11)), 3);
        assert!(cache.store().entries.is_empty());
    }

    #[test]
    fn old_answers_are_not_used() {
        let cache = Cache::new(Duration::ZERO, 10);
        put(&cache, "a", answer(1, 1));
        assert_eq!(value(&cache, "a"), None);
        cache.remove_expired();
        assert!(cache.store().entries.is_empty());
    }
}
