//! Pause of the indexers that keep failing, like the provider status of Radarr and Sonarr:
//! from the third failure in a row, searches leave the indexer alone for a growing time
//! (5 minutes, 15, 30, 1 hour, 3, 6, 12, then 24 hours). A site that is down is not
//! hammered and a private tracker does not hold the account responsible for too many
//! requests. A success, or a successful test, ends the pause.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use serde::Serialize;

/// Pause after each failure in a row, in seconds.
const PERIODS: [i64; 11] = [
    0, 0, 0, 300, 900, 1800, 3600, 10_800, 21_600, 43_200, 86_400,
];

/// Failure state of an indexer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub failures: u32,
    /// Unix epoch milliseconds; searches skip the indexer until then.
    pub paused_until: Option<i64>,
    pub last_error: String,
}

impl Status {
    pub fn paused_at(&self, now_ms: i64) -> bool {
        self.paused_until.is_some_and(|until| now_ms < until)
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Status of the indexers by id.
#[derive(Debug, Default)]
pub struct Backoff {
    entries: Mutex<HashMap<i64, Status>>,
}

impl Backoff {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a failure and returns the new status.
    pub fn fail(&self, id: i64, error: &str) -> Status {
        self.fail_at(id, error, now_ms())
    }

    pub fn fail_at(&self, id: i64, error: &str, now_ms: i64) -> Status {
        let Ok(mut entries) = self.entries.lock() else {
            return Status::default();
        };
        let status = entries.entry(id).or_default();
        status.failures = status.failures.saturating_add(1);
        status.last_error = error.to_owned();
        let period = PERIODS[(status.failures as usize).min(PERIODS.len() - 1)];
        status.paused_until = (period > 0).then_some(now_ms + period * 1000);
        status.clone()
    }

    /// Clears the failures of an indexer.
    pub fn ok(&self, id: i64) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.remove(&id);
        }
    }

    /// The status when the indexer is paused now.
    pub fn paused(&self, id: i64) -> Option<Status> {
        self.paused_at(id, now_ms())
    }

    pub fn paused_at(&self, id: i64, now_ms: i64) -> Option<Status> {
        let entries = self.entries.lock().ok()?;
        entries.get(&id).filter(|s| s.paused_at(now_ms)).cloned()
    }

    /// Every indexer that failed recently.
    pub fn all(&self) -> HashMap<i64, Status> {
        self.entries
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escalation_and_reset() {
        let backoff = Backoff::new();
        let now = 1_000_000;
        assert!(backoff.paused_at(1, now).is_none());
        backoff.fail_at(1, "down", now);
        backoff.fail_at(1, "down", now);
        assert!(
            backoff.paused_at(1, now).is_none(),
            "two failures do not pause"
        );
        let third = backoff.fail_at(1, "down", now);
        assert_eq!(third.failures, 3);
        assert_eq!(third.paused_until, Some(now + 300_000));
        assert!(backoff.paused_at(1, now + 1000).is_some());
        assert_eq!(
            backoff.fail_at(1, "down", now).paused_until,
            Some(now + 900_000)
        );
        for _ in 0..20 {
            backoff.fail_at(1, "down", now);
        }
        assert_eq!(backoff.all()[&1].paused_until, Some(now + 86_400_000));
        assert!(backoff.paused_at(1, now + 86_400_001).is_none());
        backoff.ok(1);
        assert!(backoff.all().is_empty());
    }
}
