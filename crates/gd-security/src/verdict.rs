//! Detections and verdicts shared by the static analysis and the sandbox test.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::severity::Severity;

/// Something noticed by an analysis, with its evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    /// Stable rule identifier, translated by the interface.
    pub rule: String,
    /// Category (processes, persistence, files, network…).
    pub category: String,
    pub severity: Severity,
    /// Evidence: process, command line, registry key, path…
    #[serde(default)]
    pub evidence: Value,
}

impl Detection {
    pub fn new(rule: &str, category: &str, severity: Severity, evidence: Value) -> Self {
        Self {
            rule: rule.to_owned(),
            category: category.to_owned(),
            severity,
            evidence,
        }
    }
}

/// Outcome of an analysis. There is deliberately no "safe" verdict: the best outcome is
/// that nothing suspicious was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// At least one critical detection.
    Malicious,
    /// High or medium detections.
    Suspicious,
    /// Nothing suspicious detected (which does not prove the absence of a threat).
    NothingDetected,
    /// Isolated test during which the game was not run (installation failed, no
    /// executable, start failed): nothing suspicious detected, but the test says little.
    Incomplete,
    /// The analysis could not be completed.
    Error,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Malicious => "malicious",
            Verdict::Suspicious => "suspicious",
            Verdict::NothingDetected => "nothing_detected",
            Verdict::Incomplete => "incomplete",
            Verdict::Error => "error",
        }
    }

    /// Verdict of a set of detections: critical → malicious, high or medium → suspicious.
    pub fn from_detections(detections: &[Detection]) -> Verdict {
        match detections.iter().map(|d| d.severity).max() {
            Some(Severity::Critical) => Verdict::Malicious,
            Some(Severity::High | Severity::Medium) => Verdict::Suspicious,
            Some(Severity::Info) | None => Verdict::NothingDetected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detection(severity: Severity) -> Detection {
        Detection::new("rule", "files", severity, json!({}))
    }

    #[test]
    fn verdict_follows_the_highest_severity() {
        assert_eq!(Verdict::from_detections(&[]), Verdict::NothingDetected);
        assert_eq!(
            Verdict::from_detections(&[detection(Severity::Info)]),
            Verdict::NothingDetected
        );
        assert_eq!(
            Verdict::from_detections(&[detection(Severity::Info), detection(Severity::Medium)]),
            Verdict::Suspicious
        );
        assert_eq!(
            Verdict::from_detections(&[detection(Severity::High), detection(Severity::Critical)]),
            Verdict::Malicious
        );
        assert_eq!(Verdict::NothingDetected.as_str(), "nothing_detected");
    }
}
