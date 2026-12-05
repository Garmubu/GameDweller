//! Pre-download and post-download security checks, rules and verdicts.
//!
//! Verdicts are deliberately honest: GameDweller never claims that a download is safe.

pub mod archives;
pub mod authenticode;
pub mod defender;
pub mod file_rules;
pub mod pe;
pub mod release_checks;
pub mod severity;
pub mod static_analysis;
pub mod torrent_meta;
pub mod verdict;

pub use severity::{RiskFlag, Severity};
pub use verdict::{Detection, Verdict};
