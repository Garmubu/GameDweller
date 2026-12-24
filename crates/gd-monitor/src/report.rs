//! Analysis of a finished test: box content, box registry, collected events and
//! Sandboxie messages are turned into observations, matched against the rules, and the
//! report is produced.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use gd_common::files::base_name;
use gd_sandbox::NetworkMode;
use gd_security::verdict::{Detection, Verdict};
use serde::Serialize;
use serde_json::json;

use crate::boxfs::{self, GameChanges, InstalledGame, LoggedMessage, PathMapping};
use crate::diagnostic::{self, Cause, Diagnostic, DiagnosticInput, NetworkLink, Outcome};
use crate::dump;
use crate::hive::RegistryEntry;
use crate::model::{
    FilterState, MonitorEvent, MonitorOutput, NETWORK_NOT_BLOCKED, NO_EXECUTABLE, ProbeResult,
    STARTUP_MS,
};
use crate::network::{self, NetworkAttempt, NetworkInput};
use crate::registry::{self, RegistryChange};
use crate::rules::{self, Description, Observation, Rule, Source};

/// Programs of Sandboxie or GameDweller that run in every box.
pub const HELPER_IMAGES: [&str; 9] = [
    "gd-probe.exe",
    "start.exe",
    "sandboxierpcss.exe",
    "sandboxiedcomlaunch.exe",
    "sandboxiecrypto.exe",
    "sandboxiebits.exe",
    "sandboxiewuau.exe",
    "conhost.exe",
    "werfault.exe",
];

/// Timeline of a test (milliseconds since the Unix epoch).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Phases {
    pub install_timeout_secs: u64,
    pub run_secs: u64,
    pub idle_secs: u64,
    pub started_at: i64,
    pub install_started_at: Option<i64>,
    pub install_finished_at: Option<i64>,
    pub run_started_at: Option<i64>,
    pub run_finished_at: Option<i64>,
    pub idle_started_at: Option<i64>,
    pub idle_finished_at: Option<i64>,
    pub finished_at: i64,
    /// The user finished the test before its planned end.
    pub shortened: bool,
    /// The user finished the test during the installation: the game did not run.
    pub install_interrupted: bool,
    /// Real duration of the execution of the game, in seconds.
    pub run_actual_secs: Option<u64>,
    /// Real duration of the idle observation, in seconds.
    pub idle_actual_secs: Option<u64>,
}

/// Everything gathered during a test.
#[derive(Debug, Clone, Default)]
pub struct AnalysisInput {
    pub box_name: String,
    pub box_folder: PathBuf,
    pub mapping: PathMapping,
    /// Real paths written by GameDweller itself in the box (probe result…).
    pub ignored_paths: Vec<String>,
    pub monitor: Option<MonitorOutput>,
    pub monitor_error: Option<String>,
    pub probe: Option<ProbeResult>,
    pub probe_error: Option<String>,
    pub messages: Vec<LoggedMessage>,
    pub registry: Vec<RegistryEntry>,
    pub registry_error: Option<String>,
    pub phases: Phases,
    pub sandboxie_version: Option<String>,
    /// Game folder and downloaded files (real paths): their programs belong to the game.
    pub game_folders: Vec<String>,
    /// Title of the game, to recognise its own settings in the registry.
    pub game_title: String,
    /// The installed game, when the test applies an update or a DLC over it.
    pub installed_game: Option<InstalledGame>,
    /// How the network was blocked.
    pub network: NetworkMode,
    /// State of the network filter at the end of the test, when it was used.
    pub filter: Option<FilterState>,
    /// Program chosen by the user for this test (relative path).
    pub chosen_executable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSummary {
    pub pid: u32,
    pub parent_pid: u32,
    pub image: String,
    pub command_line: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSummary {
    /// Highest processor usage of a process, in percent of one logical processor.
    pub peak_cpu_percent: f64,
    pub peak_memory_mb: f64,
    /// Highest average processor usage during the idle observation by a process without
    /// a visible window.
    pub idle_cpu_without_window: f64,
    pub idle_cpu_process: Option<String>,
}

/// Why the game did not run during a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IncompleteReason {
    /// The user finished the test during the installation.
    InstallInterrupted,
    /// The installation failed (see the error of the probe).
    InstallFailed,
    /// The installation gave no executable (the error of the probe lists the files).
    NoExecutable,
    /// The game could not be started.
    RunFailed,
    /// The probe ended, or stopped answering, without running the game.
    NotRun,
    /// The game crashed during the execution (see the diagnostic).
    GameCrashed,
    /// The game stopped responding during the execution (see the diagnostic).
    GameHung,
    /// Sandboxie refused to copy a file into the box: the update could not change it.
    FileTooLarge,
    /// The folder of the installed game changed during the test of its update.
    GameChanged,
    /// The network filter could not be turned on: nothing was started.
    FilterUnavailable,
    /// The network filter was turned off during the test: the programs were stopped.
    FilterLost,
    /// The game never started for good, probably because its engine does not bear the strict
    /// blocking of the network.
    NetworkBlocked,
    /// The game did not open, for a known cause (see the synthesis of the diagnostic).
    NotStarted,
}

/// Engines based on Chromium: some of their versions wait for ever for the network settings,
/// or stop, when the network devices are closed.
const CHROMIUM_ENGINES: [&str; 3] = ["rpgmaker_mv", "nwjs", "electron"];

fn is_chromium(diagnostic: &Diagnostic) -> bool {
    let engine = diagnostic.synthesis.engine.as_deref();
    engine.is_some_and(|engine| CHROMIUM_ENGINES.contains(&engine))
}

/// Whether the strict blocking of the network may explain that the game did not run normally:
/// the test is then worth doing again with the network filter.
fn is_network_suspected(diagnostic: &Diagnostic) -> bool {
    let synthesis = &diagnostic.synthesis;
    if !matches!(synthesis.cause, None | Some(Cause::Message(_))) {
        return false;
    }
    let is_chromium = is_chromium(diagnostic);
    match diagnostic.outcome {
        Outcome::RanNormally => false,
        Outcome::Crashed | Outcome::Hung | Outcome::Stalled => {
            is_chromium || synthesis.network != NetworkLink::None
        }
        Outcome::NoWindow => is_chromium,
        Outcome::ClosedByUser => is_chromium && synthesis.at_ms.is_some_and(|at| at < STARTUP_MS),
    }
}

/// Why the game did not run, if it did not.
fn incomplete_reason(probe: Option<&ProbeResult>) -> Option<IncompleteReason> {
    let Some(probe) = probe else {
        return Some(IncompleteReason::NotRun);
    };
    if let Some(error) = &probe.install_error {
        return Some(match error.code.as_str() {
            NO_EXECUTABLE => IncompleteReason::NoExecutable,
            NETWORK_NOT_BLOCKED => IncompleteReason::FilterUnavailable,
            _ => IncompleteReason::InstallFailed,
        });
    }
    if probe.run_error.is_some() {
        return Some(IncompleteReason::RunFailed);
    }
    probe
        .run_started_at
        .is_none()
        .then_some(IncompleteReason::NotRun)
}

/// Report of an isolated test, stored as JSON with the security report.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxReport {
    pub box_name: String,
    pub sandboxie_version: Option<String>,
    pub phases: Phases,
    pub probe: Option<ProbeResult>,
    pub errors: Vec<String>,
    /// The ETW collection worked.
    pub collected: bool,
    pub processes: Vec<ProcessSummary>,
    pub process_count: usize,
    pub files_written: usize,
    pub executables_written: usize,
    /// Registry changes (kept for the reports written before version 0.2.3).
    pub registry_changes: usize,
    pub registry_changes_total: usize,
    /// Changes made in every test (Windows, Sandboxie, probe).
    pub registry_changes_background: usize,
    pub registry_changes_notable: usize,
    /// Changes listed in the report: detections first, 500 at most.
    pub registry_entries: Vec<RegistryChange>,
    /// Distinct destinations (names, `address:port`).
    pub network_attempts: Vec<String>,
    /// Network attempts grouped by program and destination.
    pub network: Vec<NetworkAttempt>,
    pub messages: Vec<LoggedMessage>,
    pub resources: ResourceSummary,
    pub detections: Vec<Detection>,
    pub rules: BTreeMap<String, Description>,
    pub omitted: BTreeMap<String, usize>,
    /// How the game ended, with the captures and logs when something went wrong.
    pub diagnostic: Option<Diagnostic>,
    /// Files that Sandboxie refused to copy into the box.
    pub files_too_large: Vec<String>,
    /// What an update changed in the installed game, as seen from the box.
    pub game_changes: Option<GameChanges>,
    /// How the network was blocked.
    pub network_mode: NetworkMode,
    /// The blocking of the network may have kept the game from running: the test can be done
    /// again with the network filter.
    pub network_suspected: bool,
    /// Program chosen by the user, for the next test of the same release.
    pub chosen_executable: Option<String>,
    /// Set when the game did not run, or crashed or hung: the verdict is then "incomplete"
    /// unless something was detected.
    pub incomplete: Option<IncompleteReason>,
    pub verdict: Verdict,
}

/// Most processes listed in the report.
const MAX_PROCESSES: usize = 100;

/// Whether a program is the probe or a Sandboxie helper (full path or file name).
pub fn is_helper(image: &str) -> bool {
    let lower = image.to_lowercase();
    HELPER_IMAGES.contains(&base_name(&lower))
}

/// Full path of the program of a command line when it is given (`"C:\x\a.exe" -s`).
pub fn program_path(command_line: &str, image: &str) -> String {
    let trimmed = command_line.trim();
    let first = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    if first.contains('\\') {
        first.to_owned()
    } else {
        image.to_owned()
    }
}

/// Resource usage from the samples.
pub fn resources(monitor: &MonitorOutput, phases: &Phases) -> ResourceSummary {
    let mut by_pid: HashMap<u32, Vec<&crate::model::ResourceSample>> = HashMap::new();
    for sample in &monitor.samples {
        by_pid.entry(sample.pid).or_default().push(sample);
    }
    let mut summary = ResourceSummary::default();
    for samples in by_pid.values_mut() {
        samples.sort_by_key(|sample| sample.time);
        for sample in samples.iter() {
            summary.peak_memory_mb = summary
                .peak_memory_mb
                .max(sample.working_set as f64 / 1_048_576.0);
        }
        for pair in samples.windows(2) {
            let elapsed = (pair[1].time - pair[0].time) as f64;
            if elapsed > 0.0 {
                let used = pair[1].cpu_ms.saturating_sub(pair[0].cpu_ms) as f64;
                summary.peak_cpu_percent = summary.peak_cpu_percent.max(used / elapsed * 100.0);
            }
        }
        let (Some(idle_start), Some(idle_end)) = (phases.idle_started_at, phases.idle_finished_at)
        else {
            continue;
        };
        let idle: Vec<_> = samples
            .iter()
            .filter(|sample| sample.time >= idle_start && sample.time <= idle_end)
            .collect();
        if idle.len() < 3 || idle.iter().any(|sample| sample.has_window) {
            continue;
        }
        let (Some(first), Some(last)) = (idle.first(), idle.last()) else {
            continue;
        };
        let elapsed = (last.time - first.time) as f64;
        // Sustained usage only: at least a minute of observation.
        if elapsed < 60_000.0 {
            continue;
        }
        let average = last.cpu_ms.saturating_sub(first.cpu_ms) as f64 / elapsed * 100.0;
        if average > summary.idle_cpu_without_window {
            summary.idle_cpu_without_window = average;
            summary.idle_cpu_process = Some(first.image.clone());
        }
    }
    summary
}

/// Analyses a test and produces the report.
pub fn analyze(input: &AnalysisInput, rules: &[Rule]) -> SandboxReport {
    let mut errors = Vec::new();
    if let Some(error) = &input.monitor_error {
        errors.push(format!("monitor: {error}"));
    }
    if let Some(error) = input
        .monitor
        .as_ref()
        .and_then(|monitor| monitor.etw_error.clone())
    {
        errors.push(format!("etw: {error}"));
    }
    if let Some(error) = &input.probe_error {
        errors.push(format!("probe: {error}"));
    }
    if let Some(error) = &input.registry_error {
        errors.push(format!("registry: {error}"));
    }

    let mut observations = Vec::new();
    let mut processes = Vec::new();
    let mut process_count = 0;
    let mut images: HashMap<u32, String> = HashMap::new();
    if let Some(monitor) = &input.monitor {
        for event in &monitor.events {
            if let MonitorEvent::ProcessStart { pid, image, .. } = event {
                images.insert(*pid, image.clone());
            }
        }
        for event in &monitor.events {
            match event {
                MonitorEvent::ProcessStart {
                    pid,
                    parent_pid,
                    image,
                    command_line,
                    ..
                } => {
                    if is_helper(image) {
                        continue;
                    }
                    process_count += 1;
                    let parent = images.get(parent_pid).cloned().unwrap_or_default();
                    if processes.len() < MAX_PROCESSES {
                        processes.push(ProcessSummary {
                            pid: *pid,
                            parent_pid: *parent_pid,
                            image: image.clone(),
                            command_line: command_line.clone(),
                        });
                    }
                    observations.push(Observation::process(
                        &program_path(command_line, image),
                        command_line,
                        json!({ "pid": pid, "image": image, "commandLine": command_line, "parent": parent }),
                    ));
                }
                MonitorEvent::ProcessAccess {
                    pid,
                    target_pid,
                    target_image,
                    access,
                    ..
                } => {
                    let mut observation = Observation::new(
                        Source::ProcessAccess,
                        json!({
                            "image": images.get(pid).cloned().unwrap_or_default(),
                            "targetPid": target_pid,
                            "target": target_image,
                            "access": format!("0x{access:x}"),
                        }),
                    );
                    observation.path = target_image.to_lowercase();
                    observations.push(observation);
                }
                MonitorEvent::ProcessEnd { .. }
                | MonitorEvent::DnsQuery { .. }
                | MonitorEvent::NetworkConnect { .. } => {}
            }
        }
    }

    let files = boxfs::list_box_files(&input.box_folder, &input.mapping, &input.ignored_paths);
    let executables_written = files
        .iter()
        .filter(|file| {
            let lower = file.path.to_lowercase();
            [".exe", ".dll", ".sys", ".scr"]
                .iter()
                .any(|ext| lower.ends_with(ext))
        })
        .count();
    for file in &files {
        observations.push(Observation::file(
            &file.path,
            json!({ "path": file.path, "size": file.size }),
        ));
    }

    let mut registry_changes = 0;
    for entry in input.registry.iter().filter(|entry| entry.changed) {
        registry_changes += 1;
        match &entry.value {
            Some(value) => observations.push(Observation::registry(
                &entry.key,
                value,
                &entry.data,
                json!({ "key": entry.key, "value": value, "data": entry.data }),
            )),
            None => {
                let mut observation =
                    Observation::new(Source::RegistryKey, json!({ "key": entry.key }));
                observation.path = entry.key.to_lowercase();
                observations.push(observation);
            }
        }
    }

    // Network attempts and Sandboxie messages.
    let network = network::analyze_network(&NetworkInput {
        monitor: input.monitor.as_ref(),
        messages: &input.messages,
        files: &files,
        game_folders: &input.game_folders,
    });
    observations.extend(network.observations);
    let mut network_attempts: Vec<String> = network
        .attempts
        .iter()
        .filter(|attempt| !attempt.target.is_empty())
        .map(|attempt| match attempt.port {
            Some(port) => format!("{}:{port}", attempt.target),
            None => attempt.target.clone(),
        })
        .collect();
    network_attempts.sort();
    network_attempts.dedup();

    let resource_summary = input
        .monitor
        .as_ref()
        .map(|monitor| resources(monitor, &input.phases))
        .unwrap_or_default();
    observations.push(rules::metric(
        "idle_cpu_without_window",
        resource_summary.idle_cpu_without_window,
        resource_summary.idle_cpu_process.as_deref().unwrap_or(""),
    ));
    observations.push(rules::metric(
        "peak_memory_mb",
        resource_summary.peak_memory_mb,
        "",
    ));

    let evaluation = rules::evaluate(rules, &observations);
    let registry = registry::summarize(&input.registry, &evaluation.detections, &input.game_title);
    let nothing_ran = input.probe.is_none() && process_count == 0 && files.is_empty();
    let diagnostic = input.probe.as_ref().and_then(|probe| {
        diagnostic::build(&DiagnosticInput {
            probe,
            monitor: input.monitor.as_ref(),
            messages: &input.messages,
            box_folder: &input.box_folder,
            mapping: &input.mapping,
            files: &files,
            game_folder: input.game_folders.first().map(String::as_str),
            data: dump::data(),
        })
    });
    // A crash, a hang, or a stall the game did not survive for 30 seconds: the game could
    // not be observed normally (no detection added). A stall followed by a normal
    // execution stays in the diagnostic, for information.
    let files_too_large = boxfs::files_too_large(&input.messages);
    let installed_game = input.installed_game.as_ref();
    let network_suspected = input.network == NetworkMode::Strict
        && diagnostic.as_ref().is_some_and(is_network_suspected);
    let filter = input.filter.as_ref();
    let incomplete = if filter.is_some_and(|filter| filter.lost) {
        Some(IncompleteReason::FilterLost)
    } else if filter.is_some_and(|filter| filter.error.is_some()) {
        Some(IncompleteReason::FilterUnavailable)
    } else if input.phases.install_interrupted {
        Some(IncompleteReason::InstallInterrupted)
    } else if installed_game
        .is_some_and(|game| files_too_large.iter().any(|name| game.has_file(name)))
    {
        // The cause of what follows: a failed installation, a crash, or nothing visible. A big
        // file of Windows (a cache of the browser…) does not matter.
        Some(IncompleteReason::FileTooLarge)
    } else {
        incomplete_reason(input.probe.as_ref())
            .or_else(|| {
                let diagnostic = diagnostic.as_ref()?;
                let never_opened = !input
                    .probe
                    .as_ref()
                    .is_some_and(|probe| probe.diagnostic.window_seen);
                match diagnostic.outcome {
                    _ if diagnostic.synthesis.cause.is_some() => Some(IncompleteReason::NotStarted),
                    // Another process of the game may have crashed while the main one waited.
                    _ if network_suspected && never_opened && is_chromium(diagnostic) => {
                        Some(IncompleteReason::NetworkBlocked)
                    }
                    Outcome::Crashed => Some(IncompleteReason::GameCrashed),
                    Outcome::Hung => Some(IncompleteReason::GameHung),
                    Outcome::Stalled if diagnostic.synthesis.stopped_after => {
                        Some(IncompleteReason::GameHung)
                    }
                    Outcome::NoWindow | Outcome::ClosedByUser if network_suspected => {
                        Some(IncompleteReason::NetworkBlocked)
                    }
                    _ => None,
                }
            })
            .or_else(|| {
                installed_game
                    .is_some_and(|game| game.changed)
                    .then_some(IncompleteReason::GameChanged)
            })
    };
    let verdict = match (
        nothing_ran,
        Verdict::from_detections(&evaluation.detections),
    ) {
        (true, _) if incomplete != Some(IncompleteReason::FilterUnavailable) => Verdict::Error,
        // What was detected during the installation stays reported as it is.
        (_, Verdict::NothingDetected) if incomplete.is_some() => Verdict::Incomplete,
        (_, verdict) => verdict,
    };
    SandboxReport {
        box_name: input.box_name.clone(),
        sandboxie_version: input.sandboxie_version.clone(),
        phases: input.phases.clone(),
        probe: input.probe.clone(),
        errors,
        collected: input.monitor.as_ref().is_some_and(|monitor| monitor.etw),
        processes,
        process_count,
        files_written: files.len(),
        executables_written,
        registry_changes,
        registry_changes_total: registry.total,
        registry_changes_background: registry.background,
        registry_changes_notable: registry.notable,
        registry_entries: registry.entries,
        network_attempts,
        network: network.attempts,
        messages: input.messages.clone(),
        resources: resource_summary,
        detections: evaluation.detections,
        rules: evaluation.descriptions,
        omitted: evaluation.omitted,
        diagnostic,
        files_too_large,
        game_changes: installed_game.map(|game| game.changes(&files)),
        network_mode: input.network,
        network_suspected,
        chosen_executable: input.chosen_executable.clone(),
        incomplete,
        verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ProbeError, ResourceSample};
    use crate::rules::embedded_rules;
    use gd_security::severity::Severity;

    fn temp_box(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-report-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Result of a probe that installed and ran the game.
    fn probe_ran() -> ProbeResult {
        ProbeResult {
            run_started_at: Some(2),
            run_finished_at: Some(3),
            ..ProbeResult::default()
        }
    }

    fn sample(time: i64, pid: u32, cpu_ms: u64, has_window: bool) -> ResourceSample {
        ResourceSample {
            time,
            pid,
            image: r"C:\Users\A\AppData\Roaming\svc.exe".into(),
            cpu_ms,
            working_set: 50 * 1_048_576,
            has_window,
        }
    }

    #[test]
    fn program_paths() {
        assert_eq!(
            program_path(r#""C:\Program Files\x\a.exe" -s"#, "a.exe"),
            r"C:\Program Files\x\a.exe"
        );
        assert_eq!(program_path(r"C:\Temp\b.exe /q", "b.exe"), r"C:\Temp\b.exe");
        assert_eq!(program_path("cmd /c dir", "cmd.exe"), "cmd.exe");
        assert_eq!(program_path("", "x.exe"), "x.exe");
    }

    #[test]
    fn detects_hidden_processor_usage() {
        let monitor = MonitorOutput {
            samples: (0..40)
                .map(|i| sample(i * 2_000, 42, (i as u64) * 1_800, false))
                .collect(),
            ..MonitorOutput::default()
        };
        let phases = Phases {
            idle_started_at: Some(0),
            idle_finished_at: Some(80_000),
            ..Phases::default()
        };
        let summary = resources(&monitor, &phases);
        assert!((summary.idle_cpu_without_window - 90.0).abs() < 1.0);
        assert!(summary.peak_cpu_percent >= 89.0);
        assert!((summary.peak_memory_mb - 50.0).abs() < 0.1);

        let visible = MonitorOutput {
            samples: (0..40)
                .map(|i| sample(i * 2_000, 42, (i as u64) * 1_800, true))
                .collect(),
            ..MonitorOutput::default()
        };
        assert_eq!(resources(&visible, &phases).idle_cpu_without_window, 0.0);
    }

    #[test]
    fn analyses_a_malicious_installer() {
        let folder = temp_box("malicious");
        let tasks = folder
            .join("drive")
            .join("C")
            .join("Windows")
            .join("System32")
            .join("Tasks");
        std::fs::create_dir_all(&tasks).unwrap();
        std::fs::write(tasks.join("Updater"), b"<Task/>").unwrap();
        let input = AnalysisInput {
            box_name: "GD_Test_7".into(),
            box_folder: folder.clone(),
            mapping: PathMapping::default(),
            monitor: Some(MonitorOutput {
                etw: true,
                events: vec![
                    MonitorEvent::ProcessStart {
                        time: 1,
                        pid: 10,
                        parent_pid: 4,
                        image: "gd-probe.exe".into(),
                        command_line: "gd-probe.exe install".into(),
                    },
                    MonitorEvent::ProcessStart {
                        time: 2,
                        pid: 11,
                        parent_pid: 10,
                        image: "setup.exe".into(),
                        command_line: r#""D:\dl\setup.exe" /VERYSILENT"#.into(),
                    },
                    MonitorEvent::ProcessStart {
                        time: 3,
                        pid: 12,
                        parent_pid: 11,
                        image: "powershell.exe".into(),
                        command_line: "powershell -c Add-MpPreference -ExclusionPath C:\\".into(),
                    },
                    MonitorEvent::DnsQuery {
                        time: 4,
                        pid: 12,
                        name: "evil.example".into(),
                    },
                ],
                ..MonitorOutput::default()
            }),
            probe: Some(ProbeResult::default()),
            registry: vec![RegistryEntry {
                key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".into(),
                value: Some("Updater".into()),
                data: r"C:\Users\A\AppData\Roaming\svc.exe".into(),
                changed: true,
                created: true,
            }],
            messages: vec![LoggedMessage {
                code: 1307,
                text: "SBIE1307 … powershell.exe [GD_Test_7]".into(),
                time: None,
            }],
            ..AnalysisInput::default()
        };
        let report = analyze(&input, &embedded_rules().unwrap());
        let rules: Vec<&str> = report.detections.iter().map(|d| d.rule.as_str()).collect();
        assert_eq!(report.verdict, Verdict::Malicious);
        assert_eq!(report.detections[0].severity, Severity::Critical);
        for expected in [
            "defender_exclusion_command",
            "powershell",
            "network_system_tool",
            "run_key",
            "scheduled_task_file",
        ] {
            assert!(
                rules.contains(&expected),
                "{expected} missing from {rules:?}"
            );
        }
        // PowerShell reaching the network is reported once, as a system tool.
        assert!(!rules.contains(&"dns_query") && !rules.contains(&"internet_blocked"));
        assert_eq!(report.process_count, 2);
        assert_eq!(report.network_attempts, vec!["evil.example"]);
        assert_eq!(report.network.len(), 2);
        assert!(report.rules.contains_key("run_key"));
        assert!(report.collected);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn quiet_installer_has_nothing_detected() {
        let folder = temp_box("quiet");
        let game = folder.join("drive").join("D").join("Games").join("Hades");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Hades.exe"), b"MZ").unwrap();
        let input = AnalysisInput {
            box_folder: folder.clone(),
            probe: Some(probe_ran()),
            registry: vec![RegistryEntry {
                key: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run".into(),
                value: Some("SecurityHealth".into()),
                data: "x".into(),
                changed: false,
                created: false,
            }],
            ..AnalysisInput::default()
        };
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.verdict, Verdict::NothingDetected);
        assert_eq!(report.files_written, 1);
        assert_eq!(report.executables_written, 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Box with the installed game, for the network tests.
    #[test]
    fn a_game_that_crashes_or_hangs_makes_the_test_incomplete() {
        use crate::model::GameEvent;

        let (folder, mut input) = game_box("crash");
        let start = input
            .probe
            .as_ref()
            .and_then(|probe| probe.run_started_at)
            .unwrap();
        if let Some(probe) = input.probe.as_mut() {
            probe.diagnostic.events.push(GameEvent::Exit {
                time: start + 2_000,
                pid: 9,
                image: r"D:\Games\Undertale\UNDERTALE.exe".into(),
                code: 0xC000_0005,
            });
        }
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.incomplete, Some(IncompleteReason::GameCrashed));
        assert_eq!(report.verdict, Verdict::Incomplete);
        let diagnostic = report.diagnostic.as_ref().unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Crashed);
        assert_eq!(diagnostic.synthesis.engine, None);
        assert!(report.detections.is_empty());

        if let Some(probe) = input.probe.as_mut() {
            probe.diagnostic.events = vec![GameEvent::HangStart {
                time: start + 2_000,
                pid: 9,
                image: r"D:\Games\Undertale\UNDERTALE.exe".into(),
            }];
        }
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.incomplete, Some(IncompleteReason::GameHung));
        assert_eq!(report.verdict, Verdict::Incomplete);

        // A stall of 30 seconds followed by a minute of normal execution: observed.
        if let Some(probe) = input.probe.as_mut() {
            probe.run_finished_at = Some(start + 95_000);
            probe.diagnostic.events.push(GameEvent::HangEnd {
                time: start + 32_000,
                pid: 9,
            });
        }
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.incomplete, None);
        assert_ne!(report.verdict, Verdict::Incomplete);
        assert_eq!(
            report
                .diagnostic
                .as_ref()
                .map(|diagnostic| diagnostic.outcome),
            Some(Outcome::Stalled)
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn game_box(name: &str) -> (PathBuf, AnalysisInput) {
        let folder = temp_box(name);
        let game = folder
            .join("drive")
            .join("D")
            .join("Games")
            .join("Undertale");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("UNDERTALE.exe"), b"MZ").unwrap();
        let input = AnalysisInput {
            box_name: "GD_Test_3".into(),
            box_folder: folder.clone(),
            probe: Some(probe_ran()),
            game_folders: vec![
                r"D:\Games\Undertale".into(),
                r"D:\Downloads\Undertale".into(),
            ],
            ..AnalysisInput::default()
        };
        (folder, input)
    }

    fn game_dns(names: &[&str]) -> MonitorOutput {
        let mut events = vec![MonitorEvent::ProcessStart {
            time: 1,
            pid: 20,
            parent_pid: 10,
            image: "UNDERTALE.exe".into(),
            command_line: r#""D:\Games\Undertale\UNDERTALE.exe""#.into(),
        }];
        for (index, name) in names.iter().enumerate() {
            events.push(MonitorEvent::DnsQuery {
                time: 2 + index as i64,
                pid: 20,
                name: (*name).into(),
            });
        }
        MonitorOutput {
            etw: true,
            events,
            ..MonitorOutput::default()
        }
    }

    #[test]
    fn a_game_stopped_by_the_strict_blocking_is_tested_again_with_the_filter() {
        use crate::model::GameEvent;

        let (folder, mut input) = game_box("strict");
        let game = folder.join("drive/D/Games/Undertale");
        std::fs::create_dir_all(game.join("www/js")).unwrap();
        std::fs::write(game.join("www/js/rpg_core.js"), b"//").unwrap();
        let start = input.probe.as_ref().and_then(|probe| probe.run_started_at);
        let start = start.unwrap();
        if let Some(probe) = input.probe.as_mut() {
            probe.diagnostic.window_seen = false;
            probe.diagnostic.events = vec![GameEvent::NoWindow {
                time: start + 20_000,
                pid: 9,
                image: r"D:\Games\Undertale\Game.exe".into(),
            }];
        }
        let rules = embedded_rules().unwrap();
        let report = analyze(&input, &rules);
        assert!(report.network_suspected);
        assert_eq!(report.incomplete, Some(IncompleteReason::NetworkBlocked));
        assert_eq!(report.verdict, Verdict::Incomplete);
        // the crash of its graphics process does not hide the reason
        let mut crashed = input.clone();
        if let Some(probe) = crashed.probe.as_mut() {
            probe.diagnostic.events.insert(
                0,
                GameEvent::Exit {
                    time: start + 2_000,
                    pid: 10,
                    image: r"D:\Games\Undertale\Game.exe".into(),
                    code: 0x8000_0003,
                },
            );
        }
        let report = analyze(&crashed, &rules);
        assert_eq!(report.incomplete, Some(IncompleteReason::NetworkBlocked));

        // with the filter, the network is no longer the likely cause
        input.network = NetworkMode::Filter;
        input.filter = Some(FilterState::default());
        let report = analyze(&input, &rules);
        assert!(!report.network_suspected);
        assert_eq!(report.incomplete, None);

        input.filter = Some(FilterState {
            lost: true,
            ..FilterState::default()
        });
        let report = analyze(&input, &rules);
        assert_eq!(report.incomplete, Some(IncompleteReason::FilterLost));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn nothing_is_started_without_the_network_filter() {
        let refused = AnalysisInput {
            network: NetworkMode::Filter,
            filter: Some(FilterState {
                error: Some("off".to_owned()),
                ..FilterState::default()
            }),
            ..AnalysisInput::default()
        };
        let not_blocked = AnalysisInput {
            network: NetworkMode::Filter,
            probe: Some(ProbeResult {
                install_error: Some(ProbeError {
                    code: NETWORK_NOT_BLOCKED.to_owned(),
                    ..ProbeError::default()
                }),
                ..ProbeResult::default()
            }),
            ..AnalysisInput::default()
        };
        for input in [refused, not_blocked] {
            let report = analyze(&input, &embedded_rules().unwrap());
            assert_eq!(report.incomplete, Some(IncompleteReason::FilterUnavailable));
            assert_eq!(report.verdict, Verdict::Incomplete);
        }
    }

    #[test]
    fn the_game_blocked_by_sandboxie_is_not_suspicious() {
        let (folder, mut input) = game_box("undertale");
        input.messages = vec![LoggedMessage {
            code: 1307,
            text: "SBIE1307 Program cannot access the Internet due to restrictions - UNDERTALE.exe [GD_Test_3]".into(),
            time: None,
        }];
        let report = analyze(&input, &embedded_rules().unwrap());
        assert!(
            report
                .detections
                .iter()
                .all(|detection| detection.severity == Severity::Info),
            "{:?}",
            report.detections
        );
        assert!(report.detections.iter().any(|d| d.rule == "game_network"));
        assert_eq!(report.verdict, Verdict::NothingDetected);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_game_contacting_steam_and_its_publisher_is_information() {
        let (folder, mut input) = game_box("steam");
        input.monitor = Some(game_dns(&["api.steampowered.com", "stats.tobyfox.example"]));
        let report = analyze(&input, &embedded_rules().unwrap());
        let rules: Vec<&str> = report.detections.iter().map(|d| d.rule.as_str()).collect();
        assert_eq!(rules, vec!["game_network"]);
        assert_eq!(report.verdict, Verdict::NothingDetected);
        assert_eq!(
            report.detections[0].evidence["targets"],
            json!(["api.steampowered.com", "stats.tobyfox.example"])
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_destination_of_the_indicator_list_is_high() {
        let (folder, mut input) = game_box("indicator");
        input.monitor = Some(game_dns(&["api.telegram.org"]));
        let report = analyze(&input, &embedded_rules().unwrap());
        let indicator = report
            .detections
            .iter()
            .find(|detection| detection.rule == "network_indicator")
            .unwrap();
        assert_eq!(indicator.severity, Severity::High);
        assert_eq!(report.verdict, Verdict::Suspicious);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn quiet_box(
        name: &str,
        probe: Option<ProbeResult>,
        phases: Phases,
    ) -> (PathBuf, SandboxReport) {
        let folder = temp_box(name);
        let installed = folder
            .join("drive")
            .join("D")
            .join("Games")
            .join("Hollow Knight");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::write(installed.join("webcache.dat"), b"x").unwrap();
        let input = AnalysisInput {
            box_folder: folder.clone(),
            probe,
            phases,
            ..AnalysisInput::default()
        };
        (folder, analyze(&input, &embedded_rules().unwrap()))
    }

    #[test]
    fn a_test_that_did_not_run_the_game_is_incomplete() {
        let install_error = |code: &str| ProbeResult {
            install_error: Some(ProbeError {
                code: code.into(),
                message: "x".into(),
                ..ProbeError::default()
            }),
            ..ProbeResult::default()
        };
        // Hollow Knight v1.5.78: `webcache.zip` taken for the archive to install.
        let cases = [
            (
                "nothing",
                Some(install_error("install_nothing")),
                IncompleteReason::InstallFailed,
            ),
            (
                "no-exe",
                Some(install_error(NO_EXECUTABLE)),
                IncompleteReason::NoExecutable,
            ),
            (
                "run-error",
                Some(ProbeResult {
                    run_started_at: Some(2),
                    run_error: Some("cannot start".into()),
                    ..ProbeResult::default()
                }),
                IncompleteReason::RunFailed,
            ),
            ("no-result", None, IncompleteReason::NotRun),
        ];
        for (name, probe, reason) in cases {
            let (folder, report) = quiet_box(name, probe, Phases::default());
            assert_eq!(report.verdict, Verdict::Incomplete, "{name}");
            assert_eq!(report.incomplete, Some(reason), "{name}");
            std::fs::remove_dir_all(&folder).unwrap();
        }
        let interrupted = Phases {
            install_interrupted: true,
            ..Phases::default()
        };
        let (folder, report) = quiet_box("interrupted", Some(ProbeResult::default()), interrupted);
        assert_eq!(
            report.incomplete,
            Some(IncompleteReason::InstallInterrupted)
        );
        assert_eq!(report.verdict, Verdict::Incomplete);
        std::fs::remove_dir_all(&folder).unwrap();

        let (folder, report) = quiet_box("ran", Some(probe_ran()), Phases::default());
        assert_eq!(report.incomplete, None);
        assert_eq!(report.verdict, Verdict::NothingDetected);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_update_that_could_not_be_applied_is_never_a_clean_test() {
        let folder = temp_box("update");
        let written = folder.join("drive").join("D").join("Hades");
        std::fs::create_dir_all(&written).unwrap();
        std::fs::write(written.join("Hades.exe"), b"MZ").unwrap();
        std::fs::write(written.join("extra.pak"), b"x").unwrap();
        let message = |file: &str| LoggedMessage {
            code: 2102,
            text: format!("SBIE2102 File is too large to copy into sandbox - {file} [B / 9]"),
            time: None,
        };
        let mut input = AnalysisInput {
            box_folder: folder.clone(),
            probe: Some(probe_ran()),
            messages: vec![message("webcacheV01.dat")],
            installed_game: Some(InstalledGame {
                folder: r"D:\Hades".into(),
                files: ["Hades.exe", "data/level.pak"].map(str::to_owned).into(),
                changed: false,
            }),
            ..AnalysisInput::default()
        };
        let rules = embedded_rules().unwrap();
        let report = analyze(&input, &rules);
        assert_eq!(report.verdict, Verdict::NothingDetected);
        assert_eq!(report.files_too_large, ["webcacheV01.dat"]);
        let changes = report.game_changes.unwrap();
        assert_eq!((changes.added, changes.modified), (1, 1));

        input.messages.push(message("level.pak"));
        let report = analyze(&input, &rules);
        assert_eq!(report.verdict, Verdict::Incomplete);
        assert_eq!(report.incomplete, Some(IncompleteReason::FileTooLarge));

        input.messages.clear();
        if let Some(game) = &mut input.installed_game {
            game.changed = true;
        }
        let report = analyze(&input, &rules);
        assert_eq!(report.verdict, Verdict::Incomplete);
        assert_eq!(report.incomplete, Some(IncompleteReason::GameChanged));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn detections_of_the_installation_keep_their_verdict() {
        let folder = temp_box("installer-only");
        let input = AnalysisInput {
            box_folder: folder.clone(),
            monitor: Some(MonitorOutput {
                etw: true,
                events: vec![MonitorEvent::ProcessStart {
                    time: 1,
                    pid: 11,
                    parent_pid: 10,
                    image: "powershell.exe".into(),
                    command_line: "powershell -c Add-MpPreference -ExclusionPath C:\\".into(),
                }],
                ..MonitorOutput::default()
            }),
            probe: Some(ProbeResult {
                run_error: Some("cannot start".into()),
                ..ProbeResult::default()
            }),
            ..AnalysisInput::default()
        };
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.verdict, Verdict::Malicious);
        assert_eq!(report.incomplete, Some(IncompleteReason::RunFailed));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn nothing_collected_is_an_error() {
        let folder = temp_box("empty");
        let input = AnalysisInput {
            box_folder: folder.clone(),
            probe_error: Some("the probe did not start".into()),
            ..AnalysisInput::default()
        };
        let report = analyze(&input, &embedded_rules().unwrap());
        assert_eq!(report.verdict, Verdict::Error);
        assert_eq!(report.errors.len(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
