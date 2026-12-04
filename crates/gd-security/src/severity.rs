//! Severity levels and risk indicators shared by every check.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Severity of a finding, from the least to the most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// A risk indicator. `code` is stable and translated by the interface; `params` holds the
/// values used in the message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskFlag {
    pub code: String,
    pub severity: Severity,
    #[serde(default)]
    pub params: Value,
}

impl RiskFlag {
    pub fn new(code: &str, severity: Severity, params: Value) -> Self {
        Self {
            code: code.to_owned(),
            severity,
            params,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severities_are_ordered() {
        assert!(Severity::Critical > Severity::High);
        assert!(Severity::High > Severity::Medium);
        assert!(Severity::Medium > Severity::Info);
        assert_eq!(Severity::Critical.as_str(), "critical");
    }

    #[test]
    fn flags_serialize_with_camel_case() {
        let flag = RiskFlag::new("no_seeders", Severity::Medium, serde_json::json!({}));
        let json = serde_json::to_value(&flag).unwrap();
        assert_eq!(json["code"], "no_seeders");
        assert_eq!(json["severity"], "medium");
    }
}
