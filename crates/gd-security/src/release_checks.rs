//! Checks on the metadata of a release, before anything is downloaded.

use serde_json::json;

use crate::severity::{RiskFlag, Severity};

/// A release less than this old, on an indexer the user does not trust, is flagged.
pub const RECENT_THRESHOLD_MS: i64 = 48 * 3_600_000;
/// Minimum number of comparable results to judge a size.
const MIN_SIZE_SAMPLES: usize = 3;
/// A size outside [median / RATIO, median × RATIO] is inconsistent.
const SIZE_RATIO: f64 = 4.0;
/// Below this size a "full game" is suspicious whatever the other results say.
const TINY_GAME_BYTES: i64 = 20 * 1024 * 1024;

/// Facts about a release used by the checks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReleaseFacts {
    pub size: Option<i64>,
    pub seeders: Option<i64>,
    pub published_at: Option<i64>,
    pub indexer_trusted: bool,
    /// The release is a complete game (not an update or a DLC only).
    pub full_game: bool,
}

/// Median of the known sizes of the full-game results of a search.
pub fn median_size(sizes: &[i64]) -> Option<i64> {
    let mut sizes: Vec<i64> = sizes.iter().copied().filter(|size| *size > 0).collect();
    if sizes.len() < MIN_SIZE_SAMPLES {
        return None;
    }
    sizes.sort_unstable();
    let middle = sizes.len() / 2;
    Some(if sizes.len().is_multiple_of(2) {
        (sizes[middle - 1] + sizes[middle]) / 2
    } else {
        sizes[middle]
    })
}

/// Computes the risk indicators of a release. `median` is the median size of the other
/// full-game results of the same game ([`median_size`]).
pub fn release_risks(facts: &ReleaseFacts, median: Option<i64>, now_ms: i64) -> Vec<RiskFlag> {
    let mut flags = Vec::new();

    if facts.seeders == Some(0) {
        flags.push(RiskFlag::new("no_seeders", Severity::Medium, json!({})));
    }

    if facts.full_game
        && let Some(size) = facts.size.filter(|size| *size > 0)
    {
        if size < TINY_GAME_BYTES {
            flags.push(RiskFlag::new(
                "size_tiny",
                Severity::High,
                json!({ "size": size }),
            ));
        } else if let Some(median) = median.filter(|median| *median > 0) {
            let ratio = size as f64 / median as f64;
            if ratio < 1.0 / SIZE_RATIO {
                flags.push(RiskFlag::new(
                    "size_much_smaller",
                    Severity::High,
                    json!({ "size": size, "median": median }),
                ));
            } else if ratio > SIZE_RATIO {
                flags.push(RiskFlag::new(
                    "size_much_larger",
                    Severity::Medium,
                    json!({ "size": size, "median": median }),
                ));
            }
        }
    }

    if !facts.indexer_trusted
        && let Some(published) = facts.published_at
        && now_ms - published < RECENT_THRESHOLD_MS
        && now_ms >= published
    {
        flags.push(RiskFlag::new(
            "recent_untrusted",
            Severity::Medium,
            json!({ "hours": (now_ms - published) / 3_600_000 }),
        ));
    }

    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: i64 = 1024 * 1024 * 1024;
    const NOW: i64 = 1_800_000_000_000;

    fn codes(flags: &[RiskFlag]) -> Vec<&str> {
        flags.iter().map(|flag| flag.code.as_str()).collect()
    }

    fn facts(size: i64) -> ReleaseFacts {
        ReleaseFacts {
            size: Some(size),
            seeders: Some(10),
            published_at: Some(NOW - 30 * 86_400_000),
            indexer_trusted: false,
            full_game: true,
        }
    }

    #[test]
    fn median_needs_enough_samples() {
        assert_eq!(median_size(&[GB, 2 * GB]), None);
        assert_eq!(median_size(&[GB, 3 * GB, 2 * GB]), Some(2 * GB));
        assert_eq!(median_size(&[GB, 2 * GB, 3 * GB, 4 * GB]), Some(5 * GB / 2));
        assert_eq!(median_size(&[0, -1, GB, 2 * GB]), None);
    }

    #[test]
    fn healthy_release_has_no_flag() {
        assert!(release_risks(&facts(50 * GB), Some(48 * GB), NOW).is_empty());
    }

    #[test]
    fn inconsistent_sizes() {
        let median = Some(50 * GB);
        assert_eq!(
            codes(&release_risks(&facts(2 * GB), median, NOW)),
            ["size_much_smaller"]
        );
        assert_eq!(
            codes(&release_risks(&facts(300 * GB), median, NOW)),
            ["size_much_larger"]
        );
        assert_eq!(
            codes(&release_risks(&facts(5 * 1024 * 1024), None, NOW)),
            ["size_tiny"]
        );
    }

    #[test]
    fn updates_and_dlcs_are_not_compared_to_full_games() {
        let mut update = facts(GB / 2);
        update.full_game = false;
        assert!(release_risks(&update, Some(50 * GB), NOW).is_empty());
    }

    #[test]
    fn no_seeders() {
        let mut dead = facts(50 * GB);
        dead.seeders = Some(0);
        assert_eq!(codes(&release_risks(&dead, None, NOW)), ["no_seeders"]);
        dead.seeders = None;
        assert!(release_risks(&dead, None, NOW).is_empty());
    }

    #[test]
    fn recent_release_on_untrusted_indexer() {
        let mut recent = facts(50 * GB);
        recent.published_at = Some(NOW - 5 * 3_600_000);
        let flags = release_risks(&recent, None, NOW);
        assert_eq!(codes(&flags), ["recent_untrusted"]);
        assert_eq!(flags[0].params["hours"], 5);
        recent.indexer_trusted = true;
        assert!(release_risks(&recent, None, NOW).is_empty());
    }
}
