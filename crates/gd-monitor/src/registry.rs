//! Registry changes of a test: classification (autostart, service, game setting…) and
//! background noise. Every test changes some keys whatever the game: Windows when a
//! program starts (MUI cache, Explorer settings), Sandboxie when the box is created, the
//! probe and the extraction. These known changes, listed in `registry-baseline.toml`, are
//! counted apart so that the few changes that matter stand out.

use std::sync::OnceLock;

use gd_security::verdict::Detection;
use serde::{Deserialize, Serialize};

use crate::hive::RegistryEntry;

/// Embedded list of the background changes.
pub const BASELINE_TOML: &str = include_str!("../registry-baseline.toml");

/// Most changes listed in a report.
pub const MAX_LISTED: usize = 500;

/// Longest data kept for one value.
const MAX_DATA: usize = 4_096;

/// A known background change.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackgroundPattern {
    /// Key pattern (`HKCU\Software\…\MuiCache\*`): `*` stands for any text, `{SID}` for a
    /// security identifier (`S-1-5-21-…`). Case is ignored.
    pub key: String,
    /// Value name pattern; without it, all the values of the key match. The key itself
    /// always matches.
    #[serde(default)]
    pub value: Option<String>,
    /// Keys under the pattern that are not background (`…\Explorer\*` but not `…\Run`).
    #[serde(default)]
    pub except: Vec<String>,
    /// Where the change comes from: `windows`, `sandboxie` or `gd-probe`.
    pub origin: String,
}

#[derive(Debug, Deserialize)]
struct BaselineFile {
    background: Vec<BackgroundPattern>,
}

/// Parses a background list.
pub fn parse_baseline(text: &str) -> Result<Vec<BackgroundPattern>, String> {
    toml::from_str::<BaselineFile>(text)
        .map(|file| file.background)
        .map_err(|error| error.to_string())
}

/// The embedded background list (empty if it cannot be read, which a test prevents).
pub fn baseline() -> &'static [BackgroundPattern] {
    static LIST: OnceLock<Vec<BackgroundPattern>> = OnceLock::new();
    LIST.get_or_init(|| parse_baseline(BASELINE_TOML).unwrap_or_default())
}

/// Whether `text` matches a pattern with `*` (any text) and `{SID}` (a security
/// identifier), ignoring case.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    fn matches(pattern: &[char], text: &[char]) -> bool {
        match pattern.split_first() {
            None => text.is_empty(),
            Some(('*', rest)) => (0..=text.len()).any(|skip| matches(rest, &text[skip..])),
            Some(('{', _)) if pattern.starts_with(&['{', 's', 'i', 'd', '}']) => {
                let rest = &pattern[5..];
                let sid = text
                    .iter()
                    .take_while(|c| c.is_ascii_digit() || **c == 's' || **c == '-')
                    .count();
                text.starts_with(&['s', '-'])
                    && (3..=sid).any(|length| matches(rest, &text[length..]))
            }
            Some((first, rest)) => text
                .split_first()
                .is_some_and(|(c, text)| c == first && matches(rest, text)),
        }
    }
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    matches(&pattern, &text)
}

/// Replaces the security identifiers of a key by `{SID}`.
pub fn generalize_sids(key: &str) -> String {
    key.split('\\')
        .map(|part| {
            let upper = part.to_uppercase();
            let is_sid = upper.starts_with("S-1-")
                && upper[4..].chars().all(|c| c.is_ascii_digit() || c == '-');
            let classes = upper.strip_suffix("_CLASSES").is_some_and(|sid| {
                sid.starts_with("S-1-") && sid[4..].chars().all(|c| c.is_ascii_digit() || c == '-')
            });
            if is_sid {
                "{SID}".to_owned()
            } else if classes {
                "{SID}_Classes".to_owned()
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\\")
}

impl BackgroundPattern {
    /// Whether a key (and value) is this background change.
    pub fn matches(&self, key: &str, value: Option<&str>) -> bool {
        let key_matches = glob_match(&self.key, key)
            // A pattern of the children of a key also covers the key itself.
            || self
                .key
                .strip_suffix("\\*")
                .is_some_and(|parent| glob_match(parent, key));
        if !key_matches || self.except.iter().any(|except| glob_match(except, key)) {
            return false;
        }
        match (&self.value, value) {
            (Some(pattern), Some(value)) => glob_match(pattern, value),
            (None, _) | (Some(_), None) => true,
        }
    }
}

/// What a registry change is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryCategory {
    /// Started with Windows or a program (Run keys, Winlogon, scheduled tasks…).
    Autostart,
    Service,
    SecurityPolicy,
    /// Uninstall information of a program.
    Uninstall,
    FileAssociation,
    /// Settings of the game itself (`HKCU\Software\<publisher>\<game>`).
    GameSetting,
    /// Change made in every test (Windows, Sandboxie, probe).
    Background,
    Other,
}

/// Whether a key or value was created in the box or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Created,
    Modified,
}

/// A registry change, as listed in the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryChange {
    pub key: String,
    /// Value name (`None` for the key itself, empty for the default value).
    pub value: Option<String>,
    pub data: String,
    pub kind: ChangeKind,
    pub category: RegistryCategory,
    /// Rule that this change triggered.
    pub detection: Option<String>,
}

/// Registry changes of a test, counted and listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistrySummary {
    pub total: usize,
    pub background: usize,
    pub notable: usize,
    pub entries: Vec<RegistryChange>,
}

fn compact(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Key of the settings of the game: `HKCU\Software\<publisher or game>\…` whose first or
/// second level is named like the game.
fn is_game_setting(key: &str, game: &str) -> bool {
    let game = compact(game);
    if game.len() < 3 {
        return false;
    }
    let lower = key.to_lowercase();
    let Some(rest) = lower.strip_prefix("hkcu\\software\\") else {
        return false;
    };
    rest.split('\\').take(2).any(|part| {
        let part = compact(part);
        part.len() >= 3
            && (part == game || part.contains(&game) || game.contains(&part))
            && !["microsoft", "classes", "policies", "wow6432node"].contains(&part.as_str())
    })
}

/// Category of a change, from its key (`game` is the title of the game). Autostart keys and
/// services are recognised before the background list, so that they are never taken for
/// background noise (Sandboxie itself sets a few policies in every box).
pub fn category(key: &str, value: Option<&str>, game: &str) -> RegistryCategory {
    let lower = key.to_lowercase();
    let has = |part: &str| lower.contains(part);
    let autostart = [
        "\\currentversion\\run",
        "\\policies\\explorer\\run",
        "\\windows nt\\currentversion\\winlogon",
        "\\image file execution options\\",
        "\\schedule\\taskcache\\",
        "\\explorer\\startupapproved\\",
    ]
    .iter()
    .any(|part| has(part))
        || (has("\\windows nt\\currentversion\\windows")
            && value.is_some_and(|value| value.to_lowercase().contains("appinit")));
    if autostart {
        return RegistryCategory::Autostart;
    }
    if lower.starts_with("hklm\\system\\currentcontrolset\\services\\") {
        return RegistryCategory::Service;
    }
    if baseline().iter().any(|pattern| pattern.matches(key, value)) {
        return RegistryCategory::Background;
    }
    if has("\\policies\\") || has("\\windows defender") || has("\\firewallpolicy") {
        return RegistryCategory::SecurityPolicy;
    }
    if has("\\currentversion\\uninstall\\") {
        return RegistryCategory::Uninstall;
    }
    let classes = (lower.starts_with("hkcu\\software\\classes\\")
        || lower.starts_with("hklm\\software\\classes\\"))
        && !has("\\local settings\\");
    if classes || has("\\explorer\\fileexts\\") {
        return RegistryCategory::FileAssociation;
    }
    if is_game_setting(key, game) {
        return RegistryCategory::GameSetting;
    }
    RegistryCategory::Other
}

/// Rule triggered by a registry entry, from the evidence of the detections.
fn detection_of(entry: &RegistryEntry, detections: &[Detection]) -> Option<String> {
    detections
        .iter()
        .find(|detection| {
            let evidence = &detection.evidence;
            evidence["key"].as_str() == Some(entry.key.as_str())
                && evidence["value"].as_str() == entry.value.as_deref()
        })
        .map(|detection| detection.rule.clone())
}

/// Counts and lists the changes of the box registry. Changes that triggered a rule come
/// first and are never background; the list is limited to [`MAX_LISTED`] entries.
pub fn summarize(
    entries: &[RegistryEntry],
    detections: &[Detection],
    game: &str,
) -> RegistrySummary {
    let mut changes: Vec<RegistryChange> = entries
        .iter()
        .filter(|entry| entry.changed)
        .map(|entry| {
            let detection = detection_of(entry, detections);
            let mut category = category(&entry.key, entry.value.as_deref(), game);
            if category == RegistryCategory::Background && detection.is_some() {
                category = RegistryCategory::Other;
            }
            RegistryChange {
                key: entry.key.clone(),
                value: entry.value.clone(),
                data: entry.data.chars().take(MAX_DATA).collect(),
                kind: if entry.created {
                    ChangeKind::Created
                } else {
                    ChangeKind::Modified
                },
                category,
                detection,
            }
        })
        .collect();
    let total = changes.len();
    let background = changes
        .iter()
        .filter(|change| change.category == RegistryCategory::Background)
        .count();
    // Detections first, then the notable changes by category, background last.
    changes.sort_by_key(|change| (change.detection.is_none(), change.category));
    changes.truncate(MAX_LISTED);
    RegistrySummary {
        total,
        background,
        notable: total - background,
        entries: changes,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::rules::{Source, embedded_rules};
    use gd_security::severity::Severity;

    fn entry(key: &str, value: Option<&str>, data: &str, created: bool) -> RegistryEntry {
        RegistryEntry {
            key: key.to_owned(),
            value: value.map(str::to_owned),
            data: data.to_owned(),
            changed: true,
            created,
        }
    }

    #[test]
    fn the_baseline_is_valid() {
        let list = parse_baseline(BASELINE_TOML).unwrap();
        assert!(!list.is_empty());
        for pattern in &list {
            assert!(
                ["windows", "sandboxie", "gd-probe"].contains(&pattern.origin.as_str()),
                "{}",
                pattern.origin
            );
            assert!(pattern.key.starts_with("HKCU\\") || pattern.key.starts_with("HKLM\\"));
        }
        assert_eq!(baseline(), list.as_slice());
    }

    /// Keys targeted by the registry rules: no background pattern may cover them.
    fn rule_keys() -> Vec<(String, Option<String>)> {
        let mut keys = Vec::new();
        for rule in embedded_rules().unwrap() {
            if !matches!(rule.source, Source::Registry | Source::RegistryKey) {
                continue;
            }
            for path in &rule.path {
                let roots: Vec<String> = if path.starts_with("hk") {
                    vec![path.clone()]
                } else {
                    ["hkcu", "hklm", "hkcu\\software", "hklm\\software"]
                        .iter()
                        .map(|root| format!("{root}{path}"))
                        .collect()
                };
                for root in roots {
                    let root = root.trim_end_matches('\\').to_owned();
                    let values: Vec<Option<String>> = if rule.value.is_empty() {
                        vec![None, Some("Updater".to_owned())]
                    } else {
                        rule.value.iter().cloned().map(Some).collect()
                    };
                    for value in values {
                        keys.push((root.clone(), value.clone()));
                        keys.push((format!("{root}\\child"), value));
                    }
                }
            }
        }
        keys
    }

    #[test]
    fn no_background_pattern_covers_a_rule() {
        let keys = rule_keys();
        assert!(keys.len() > 30);
        for pattern in baseline() {
            for (key, value) in &keys {
                assert!(
                    !pattern.matches(key, value.as_deref()),
                    "{} covers {key} {value:?}",
                    pattern.key
                );
            }
        }
    }

    #[test]
    fn patterns() {
        assert!(glob_match(
            r"HKCU\Software\*\MuiCache\*",
            r"hkcu\software\a\b\muicache\x"
        ));
        assert!(!glob_match(
            r"HKCU\Software\*\MuiCache\*",
            r"hkcu\software\a\b\other"
        ));
        assert!(glob_match(
            r"HKU\{SID}\Software",
            r"HKU\S-1-5-21-1004336348-1177238915-682003330-512\Software"
        ));
        assert!(!glob_match(r"HKU\{SID}\Software", r"HKU\Default\Software"));
        let explorer = BackgroundPattern {
            key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\*".to_owned(),
            value: None,
            except: vec![
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders*"
                    .to_owned(),
            ],
            origin: "windows".to_owned(),
        };
        assert!(explorer.matches(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer",
            None
        ));
        assert!(explorer.matches(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            Some("Hidden")
        ));
        assert!(!explorer.matches(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders",
            Some("AppData")
        ));
        assert_eq!(
            generalize_sids(r"HKLM\SOFTWARE\X\S-1-5-21-1-2-3-1001\S-1-5-21-1-2-3-1001_Classes"),
            r"HKLM\SOFTWARE\X\{SID}\{SID}_Classes"
        );
    }

    #[test]
    fn the_settings_of_sandboxie_are_background() {
        // Measured on the GitHub runner with a program that does nothing.
        let measured = [
            (
                r"HKCU\software\Microsoft\Windows\CurrentVersion\Explorer\BrowseNewProcess",
                Some("BrowseNewProcess"),
            ),
            (
                r"HKCU\software\Microsoft\Windows\CurrentVersion\Shell Extensions\Cached",
                Some(
                    "{289AF617-1CC3-42A6-926C-E6A863F0E3BA} {ADD8BA80-002B-11D0-8F0F-00C04FD7D062} 0xFFFF",
                ),
            ),
            (r"HKCU\software\SandboxAutoExec", Some("")),
            (
                r"HKLM\software\Classes\Unknown\shell\Open\command",
                Some("DelegateExecute"),
            ),
            (r"HKLM\software\microsoft\ole", Some("EnableDCOM")),
            (r"HKLM\software\policies\microsoft\Edge", None),
            (
                r"HKLM\software\policies\microsoft\Edge",
                Some("StartupBoostEnabled"),
            ),
            (
                r"HKLM\software\policies\microsoft\windows\Installer",
                Some("Logging"),
            ),
            (
                r"HKLM\software\policies\microsoft\windows\WinRM\Client",
                Some("AllowNegotiate"),
            ),
        ];
        for (key, value) in measured {
            assert_eq!(
                category(key, value, "Game"),
                RegistryCategory::Background,
                "{key} {value:?}"
            );
        }
        // Another policy under the same key is not background.
        assert_eq!(
            category(
                r"HKLM\software\policies\microsoft\Edge",
                Some("ExtensionInstallForcelist"),
                "Game"
            ),
            RegistryCategory::SecurityPolicy
        );
    }

    #[test]
    fn categories() {
        let game = "Hollow Knight";
        let cases = [
            (
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                Some("Updater"),
                RegistryCategory::Autostart,
            ),
            (
                r"HKLM\SYSTEM\CurrentControlSet\Services\Evil",
                None,
                RegistryCategory::Service,
            ),
            (
                r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender",
                Some("DisableAntiSpyware"),
                RegistryCategory::SecurityPolicy,
            ),
            (
                r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Hollow Knight_is1",
                Some("DisplayName"),
                RegistryCategory::Uninstall,
            ),
            (
                r"HKCU\Software\Classes\.hk",
                None,
                RegistryCategory::FileAssociation,
            ),
            (
                r"HKCU\Software\Team Cherry\Hollow Knight",
                Some("Screenmanager Resolution Width"),
                RegistryCategory::GameSetting,
            ),
            (r"HKCU\Software\Some Tool", None, RegistryCategory::Other),
        ];
        for (key, value, expected) in cases {
            assert_eq!(category(key, value, game), expected, "{key}");
        }
    }

    #[test]
    fn summary_counts_and_orders_the_changes() {
        let entries = vec![
            entry(
                r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache",
                Some(r"C:\Games\Hollow Knight\Hollow Knight.exe.FriendlyAppName"),
                "Hollow Knight",
                true,
            ),
            entry(r"HKCU\Software\Team Cherry\Hollow Knight", None, "", true),
            entry(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                Some("Updater"),
                r"C:\Users\A\AppData\Roaming\svc.exe",
                true,
            ),
            RegistryEntry {
                changed: false,
                ..entry(r"HKCU\Software\Unchanged", None, "", false)
            },
        ];
        let detections = vec![Detection::new(
            "run_key",
            "persistence",
            Severity::High,
            json!({
                "key": r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "value": "Updater",
                "data": r"C:\Users\A\AppData\Roaming\svc.exe",
            }),
        )];
        let summary = summarize(&entries, &detections, "Hollow Knight");
        assert_eq!(
            (summary.total, summary.background, summary.notable),
            (3, 1, 2)
        );
        assert_eq!(summary.entries[0].detection.as_deref(), Some("run_key"));
        assert_eq!(summary.entries[0].category, RegistryCategory::Autostart);
        assert_eq!(summary.entries[1].category, RegistryCategory::GameSetting);
        assert_eq!(summary.entries[2].category, RegistryCategory::Background);
        assert_eq!(summary.entries[2].kind, ChangeKind::Created);
    }

    #[test]
    fn the_list_keeps_the_detections() {
        let mut entries: Vec<RegistryEntry> = (0..600)
            .map(|i| entry(&format!(r"HKCU\Software\Tool\Key{i}"), None, "", true))
            .collect();
        entries.push(entry(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            Some("Updater"),
            "x",
            false,
        ));
        let detections = vec![Detection::new(
            "run_key",
            "persistence",
            Severity::High,
            json!({ "key": r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "value": "Updater" }),
        )];
        let summary = summarize(&entries, &detections, "Game");
        assert_eq!(summary.total, 601);
        assert_eq!(summary.entries.len(), MAX_LISTED);
        assert_eq!(summary.entries[0].detection.as_deref(), Some("run_key"));
        assert_eq!(summary.entries[0].kind, ChangeKind::Modified);
    }
}
