//! Pre-download and post-download security checks, rules and verdicts.
//!
//! Verdicts are deliberately honest: GameDweller never claims that a download is safe.

pub mod file_rules;
pub mod release_checks;
pub mod severity;
pub mod torrent_meta;

pub use severity::{RiskFlag, Severity};
