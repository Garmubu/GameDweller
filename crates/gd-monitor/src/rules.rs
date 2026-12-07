//! Rule engine of the isolated test. The rules are defined in `rules.toml`, embedded in
//! the binary.

use std::collections::BTreeMap;

use gd_security::severity::Severity;
use gd_security::verdict::Detection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Embedded rule file.
pub const RULES_TOML: &str = include_str!("../rules.toml");

/// Most detections kept for one rule.
const MAX_PER_RULE: usize = 20;

/// Kind of observation a rule applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Process,
    File,
    Registry,
    RegistryKey,
    Dns,
    Network,
    ProcessAccess,
    Message,
    Resource,
    /// Network activity of one program, or a sequence of network attempts (see
    /// [`crate::network`]).
    NetworkActivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    pub fr: String,
    pub en: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rule {
    pub id: String,
    pub category: String,
    pub severity: Severity,
    pub source: Source,
    pub description: Description,
    #[serde(default)]
    pub image: Vec<String>,
    #[serde(default)]
    pub command_line: Vec<String>,
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub extension: Vec<String>,
    #[serde(default)]
    pub value: Vec<String>,
    #[serde(default)]
    pub data: Vec<String>,
    #[serde(default)]
    pub code: Vec<u32>,
    #[serde(default)]
    pub metric: Option<String>,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// The observation carries at least one of these tags (program of the game, system
    /// tool, destination of the indicator list…).
    #[serde(default)]
    pub tag: Vec<String>,
    /// The observation carries none of these tags.
    #[serde(default)]
    pub not_tag: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RuleFile {
    rules: Vec<Rule>,
}

/// Errors of the rule file.
#[derive(Debug, thiserror::Error)]
pub enum RuleError {
    #[error("the rule file is invalid: {0}")]
    Parse(String),
    #[error("duplicate rule {0}")]
    Duplicate(String),
    #[error("rule {0} has no condition")]
    Empty(String),
}

/// Parses and checks a rule file.
pub fn parse_rules(text: &str) -> Result<Vec<Rule>, RuleError> {
    let file: RuleFile =
        toml::from_str(text).map_err(|error| RuleError::Parse(error.to_string()))?;
    let mut seen = std::collections::HashSet::new();
    let mut rules = Vec::with_capacity(file.rules.len());
    for mut rule in file.rules {
        if !seen.insert(rule.id.clone()) {
            return Err(RuleError::Duplicate(rule.id));
        }
        let lower = |values: &mut Vec<String>| {
            for value in values.iter_mut() {
                *value = value.to_lowercase();
            }
        };
        lower(&mut rule.image);
        lower(&mut rule.command_line);
        lower(&mut rule.path);
        lower(&mut rule.extension);
        lower(&mut rule.value);
        lower(&mut rule.data);
        lower(&mut rule.exclude);
        lower(&mut rule.tag);
        lower(&mut rule.not_tag);
        let has_condition = !(rule.image.is_empty()
            && rule.tag.is_empty()
            && rule.command_line.is_empty()
            && rule.path.is_empty()
            && rule.extension.is_empty()
            && rule.value.is_empty()
            && rule.data.is_empty()
            && rule.code.is_empty()
            && rule.metric.is_none());
        // Sources whose mere presence is meaningful.
        let presence = matches!(
            rule.source,
            Source::Dns | Source::Network | Source::ProcessAccess
        );
        if !has_condition && !presence {
            return Err(RuleError::Empty(rule.id));
        }
        rules.push(rule);
    }
    Ok(rules)
}

/// Rules embedded in the binary.
pub fn embedded_rules() -> Result<Vec<Rule>, RuleError> {
    parse_rules(RULES_TOML)
}

/// Something observed during the test, ready to be matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub source: Source,
    /// Process image file name.
    pub image: String,
    pub command_line: String,
    /// File path, registry key or process image path.
    pub path: String,
    pub extension: String,
    /// Registry value name.
    pub value: String,
    /// Registry value data.
    pub data: String,
    pub code: Option<u32>,
    pub metric: Option<(String, f64)>,
    /// Facts established by the analysis (`game`, `system_tool`, `indicator`…).
    pub tags: Vec<String>,
    /// Evidence shown in the report.
    pub evidence: Value,
}

impl Observation {
    pub fn new(source: Source, evidence: Value) -> Self {
        Observation {
            source,
            image: String::new(),
            command_line: String::new(),
            path: String::new(),
            extension: String::new(),
            value: String::new(),
            data: String::new(),
            code: None,
            metric: None,
            tags: Vec::new(),
            evidence,
        }
    }

    pub fn process(image_path: &str, command_line: &str, evidence: Value) -> Self {
        let path = image_path.to_lowercase();
        let image = file_name(&path);
        Observation {
            extension: extension(&image),
            image,
            command_line: format!(" {} ", command_line.to_lowercase()),
            path,
            ..Observation::new(Source::Process, evidence)
        }
    }

    pub fn file(path: &str, evidence: Value) -> Self {
        let path = path.to_lowercase();
        Observation {
            extension: extension(&path),
            image: file_name(&path),
            path,
            ..Observation::new(Source::File, evidence)
        }
    }

    pub fn registry(key: &str, value: &str, data: &str, evidence: Value) -> Self {
        Observation {
            path: key.to_lowercase(),
            value: value.to_lowercase(),
            data: data.to_lowercase(),
            ..Observation::new(Source::Registry, evidence)
        }
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

fn extension(path: &str) -> String {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_owned(),
        _ => String::new(),
    }
}

fn any_contains(patterns: &[String], text: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| text.contains(pattern.as_str()))
}

impl Rule {
    /// Whether the rule matches an observation.
    pub fn matches(&self, observation: &Observation) -> bool {
        if self.source != observation.source {
            return false;
        }
        if !self.image.is_empty() && !self.image.contains(&observation.image) {
            return false;
        }
        if !self.command_line.is_empty()
            && !any_contains(&self.command_line, &observation.command_line)
        {
            return false;
        }
        if !self.path.is_empty() {
            let matched = if self.source == Source::RegistryKey {
                // Direct children of the given keys.
                self.path.iter().any(|prefix| {
                    observation
                        .path
                        .strip_prefix(prefix.as_str())
                        .is_some_and(|rest| !rest.is_empty() && !rest.contains('\\'))
                })
            } else {
                any_contains(&self.path, &observation.path)
            };
            if !matched {
                return false;
            }
        }
        if !self.extension.is_empty() && !self.extension.contains(&observation.extension) {
            return false;
        }
        if !self.value.is_empty() && !self.value.contains(&observation.value) {
            return false;
        }
        if !self.data.is_empty() {
            let data = observation.data.trim();
            // One-character patterns ("0") must match the whole data.
            let found = self.data.iter().any(|pattern| {
                data == pattern || (pattern.len() > 1 && data.contains(pattern.as_str()))
            });
            if !found {
                return false;
            }
        }
        if !self.code.is_empty()
            && !observation
                .code
                .is_some_and(|code| self.code.contains(&code))
        {
            return false;
        }
        if let Some(metric) = &self.metric {
            let Some((name, measured)) = &observation.metric else {
                return false;
            };
            if name != metric || *measured < self.threshold.unwrap_or(0.0) {
                return false;
            }
        }
        if !self.tag.is_empty() && !self.tag.iter().any(|tag| observation.tags.contains(tag)) {
            return false;
        }
        if self
            .not_tag
            .iter()
            .any(|tag| observation.tags.contains(tag))
        {
            return false;
        }
        if !self.exclude.is_empty() {
            let haystacks = [
                observation.path.as_str(),
                observation.command_line.as_str(),
                observation.data.as_str(),
                observation.image.as_str(),
            ];
            if haystacks
                .iter()
                .any(|text| any_contains(&self.exclude, text))
            {
                return false;
            }
        }
        true
    }
}

/// Result of the rule engine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Evaluation {
    pub detections: Vec<Detection>,
    /// Descriptions of the rules that produced a detection.
    pub descriptions: BTreeMap<String, Description>,
    /// Matches beyond the per-rule limit.
    pub omitted: BTreeMap<String, usize>,
}

/// Applies the rules to the observations.
pub fn evaluate(rules: &[Rule], observations: &[Observation]) -> Evaluation {
    let mut evaluation = Evaluation::default();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for rule in rules {
        let mut seen: Vec<&Value> = Vec::new();
        for observation in observations.iter().filter(|o| rule.matches(o)) {
            if seen.contains(&&observation.evidence) {
                continue;
            }
            seen.push(&observation.evidence);
            let count = counts.entry(rule.id.as_str()).or_insert(0);
            *count += 1;
            if *count > MAX_PER_RULE {
                *evaluation.omitted.entry(rule.id.clone()).or_insert(0) += 1;
                continue;
            }
            evaluation.detections.push(Detection::new(
                &rule.id,
                &rule.category,
                rule.severity,
                observation.evidence.clone(),
            ));
            evaluation
                .descriptions
                .entry(rule.id.clone())
                .or_insert_with(|| rule.description.clone());
        }
    }
    evaluation
        .detections
        .sort_by_key(|detection| std::cmp::Reverse(detection.severity));
    evaluation
}

/// Evidence of a resource measure.
pub fn metric(name: &str, value: f64, process: &str) -> Observation {
    Observation {
        metric: Some((name.to_owned(), value)),
        ..Observation::new(
            Source::Resource,
            json!({ "metric": name, "value": (value * 10.0).round() / 10.0, "process": process }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<Rule> {
        embedded_rules().unwrap()
    }

    fn detected(observation: Observation) -> Vec<String> {
        evaluate(&rules(), &[observation])
            .detections
            .into_iter()
            .map(|d| d.rule)
            .collect()
    }

    #[test]
    fn embedded_rules_are_valid() {
        let rules = rules();
        assert!(rules.len() >= 40);
        assert!(rules.iter().any(|r| r.severity == Severity::Critical));
        let docs = include_str!("../../../docs/security-rules.md");
        for rule in &rules {
            assert!(!rule.description.fr.is_empty() && !rule.description.en.is_empty());
            assert!(
                docs.contains(&format!("`{}`", rule.id)),
                "{} is not documented",
                rule.id
            );
        }
    }

    #[test]
    fn rejects_invalid_files() {
        let duplicate = "[[rules]]\nid='a'\ncategory='x'\nseverity='info'\nsource='process'\nimage=['a.exe']\ndescription.fr='a'\ndescription.en='a'\n";
        assert!(matches!(
            parse_rules(&duplicate.repeat(2)),
            Err(RuleError::Duplicate(_))
        ));
        let empty = "[[rules]]\nid='a'\ncategory='x'\nseverity='info'\nsource='file'\ndescription.fr='a'\ndescription.en='a'\n";
        assert!(matches!(parse_rules(empty), Err(RuleError::Empty(_))));
        assert!(matches!(parse_rules("nope"), Err(RuleError::Parse(_))));
    }

    #[test]
    fn process_rules() {
        let defender = Observation::process(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            "powershell -Command Set-MpPreference -DisableRealtimeMonitoring $true",
            json!(1),
        );
        let rules = detected(defender);
        assert!(rules.contains(&"defender_disable_command".to_owned()));
        assert!(rules.contains(&"powershell".to_owned()));

        let encoded = Observation::process(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            "powershell.exe -NoP -Enc SQBFAFgA",
            json!(2),
        );
        assert!(detected(encoded).contains(&"encoded_command".to_owned()));

        let shadows = Observation::process(
            r"C:\Windows\System32\vssadmin.exe",
            "vssadmin delete shadows /all /quiet",
            json!(3),
        );
        assert_eq!(detected(shadows), vec!["shadow_copies_deleted"]);

        let task = Observation::process(
            r"C:\Windows\System32\schtasks.exe",
            "schtasks /Create /SC ONLOGON /TN x /TR y",
            json!(4),
        );
        assert_eq!(detected(task), vec!["scheduled_task_command"]);

        let regsvr = Observation::process(
            r"C:\Windows\SysWOW64\regsvr32.exe",
            "regsvr32 /s game.ocx",
            json!(5),
        );
        assert_eq!(detected(regsvr), vec!["living_off_the_land"]);

        let temp =
            Observation::process(r"C:\Users\A\AppData\Local\Temp\x7.exe", "x7.exe", json!(6));
        assert_eq!(detected(temp), vec!["temp_executable"]);
        let inno = Observation::process(
            r"C:\Users\A\AppData\Local\Temp\is-ABCD.tmp\setup.tmp",
            "setup.tmp",
            json!(7),
        );
        assert!(detected(inno).is_empty());

        let shell =
            Observation::process(r"C:\Windows\System32\cmd.exe", "cmd /c copy a b", json!(8));
        assert_eq!(detected(shell), vec!["command_shell"]);
    }

    #[test]
    fn file_rules() {
        let dll = Observation::file(r"C:\Windows\System32\evilhook.dll", json!(1));
        assert_eq!(detected(dll), vec!["system_folder_write"]);
        let redist = Observation::file(r"C:\Windows\System32\msvcp140.dll", json!(2));
        assert!(detected(redist).is_empty());
        let task = Observation::file(r"C:\Windows\System32\Tasks\Updater", json!(3));
        assert_eq!(detected(task), vec!["scheduled_task_file"]);
        let hosts = Observation::file(r"C:\Windows\System32\drivers\etc\hosts", json!(4));
        assert_eq!(detected(hosts), vec!["hosts_modified"]);
        let startup = Observation::file(
            r"C:\Users\A\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\run.lnk",
            json!(5),
        );
        assert_eq!(detected(startup), vec!["startup_folder"]);
        let roaming = Observation::file(r"C:\Users\A\AppData\Roaming\Helper\svc.exe", json!(6));
        assert_eq!(detected(roaming), vec!["appdata_executable"]);
        let game = Observation::file(r"D:\Games\Hades\Hades.exe", json!(7));
        assert!(detected(game).is_empty());
    }

    #[test]
    fn registry_rules() {
        let run = Observation::registry(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "Updater",
            r"C:\x.exe",
            json!(1),
        );
        assert_eq!(detected(run), vec!["run_key"]);
        let uac = Observation::registry(
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\System",
            "EnableLUA",
            "0",
            json!(2),
        );
        assert_eq!(detected(uac), vec!["uac_disabled"]);
        let uac_on = Observation::registry(
            r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\System",
            "EnableLUA",
            "1",
            json!(3),
        );
        assert!(detected(uac_on).is_empty());
        let policy = Observation::registry(
            r"HKLM\Software\Policies\Microsoft\Windows Defender\Real-Time Protection",
            "DisableRealtimeMonitoring",
            "1",
            json!(4),
        );
        assert_eq!(detected(policy), vec!["defender_policy"]);
        let mut service = Observation::new(Source::RegistryKey, json!(5));
        service.path = r"hklm\system\currentcontrolset\services\evilsvc".into();
        assert_eq!(detected(service), vec!["service_created"]);
        let mut parameters = Observation::new(Source::RegistryKey, json!(6));
        parameters.path = r"hklm\system\currentcontrolset\services\evilsvc\parameters".into();
        assert!(detected(parameters).is_empty());
    }

    #[test]
    fn other_rules() {
        let mut message = Observation::new(Source::Message, json!(1));
        message.code = Some(2103);
        assert_eq!(detected(message), vec!["driver_load_blocked"]);
        let dns = Observation::new(Source::Dns, json!({"name": "pool.miner.example"}));
        assert_eq!(detected(dns), vec!["dns_query"]);
        let miner = metric("idle_cpu_without_window", 92.0, "svc.exe");
        assert_eq!(detected(miner), vec!["hidden_cpu_usage"]);
        let quiet = metric("idle_cpu_without_window", 3.0, "svc.exe");
        assert!(detected(quiet).is_empty());
    }

    #[test]
    fn limits_repeated_detections() {
        let observations: Vec<Observation> = (0..30)
            .map(|i| Observation::file(&format!(r"C:\Windows\System32\drv{i}.dll"), json!(i)))
            .collect();
        let evaluation = evaluate(&rules(), &observations);
        assert_eq!(evaluation.detections.len(), MAX_PER_RULE);
        assert_eq!(evaluation.omitted.get("system_folder_write"), Some(&10));
        assert!(evaluation.descriptions.contains_key("system_folder_write"));
        let same = vec![Observation::file(r"C:\Windows\System32\a.dll", json!("x")); 3];
        assert_eq!(evaluate(&rules(), &same).detections.len(), 1);
    }
}
