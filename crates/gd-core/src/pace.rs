//! Pace of the searches made without the user waiting (cross-seed, updates of the games):
//! they share it, so that a site never receives their requests in a burst.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Pause between two of these requests to the same indexer.
pub const REQUEST_SPACING: Duration = Duration::from_secs(10);

/// Spaces the requests to each indexer.
#[derive(Debug, Default)]
pub struct Limiter {
    next: HashMap<i64, Instant>,
}

impl Limiter {
    /// Books the next request to an indexer and returns how long to wait before making it.
    pub fn book(&mut self, indexer_id: i64, now: Instant) -> Duration {
        let at = self.next.get(&indexer_id).map_or(now, |at| (*at).max(now));
        self.next.insert(indexer_id, at + REQUEST_SPACING);
        at - now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_to_one_indexer_are_spaced() {
        let mut limiter = Limiter::default();
        let now = Instant::now();
        assert_eq!(limiter.book(1, now), Duration::ZERO);
        assert_eq!(limiter.book(1, now), REQUEST_SPACING);
        assert_eq!(limiter.book(1, now), REQUEST_SPACING * 2);
        // another indexer does not wait for the first
        assert_eq!(limiter.book(2, now), Duration::ZERO);
    }
}
