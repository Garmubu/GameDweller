//! Data exchanged between the probe, the collector and the application.

use std::net::{Ipv4Addr, SocketAddrV4};

use gd_install::prerequisites::Requirements;
use serde::{Deserialize, Serialize};

/// Event recorded by the collector for a process of the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MonitorEvent {
    ProcessStart {
        time: i64,
        pid: u32,
        parent_pid: u32,
        image: String,
        command_line: String,
    },
    ProcessEnd {
        time: i64,
        pid: u32,
    },
    DnsQuery {
        time: i64,
        pid: u32,
        name: String,
    },
    NetworkConnect {
        time: i64,
        pid: u32,
        address: String,
        port: u16,
    },
    /// A box process opened a process outside of the box with write or thread
    /// creation rights.
    ProcessAccess {
        time: i64,
        pid: u32,
        target_pid: u32,
        target_image: String,
        access: u32,
    },
}

impl MonitorEvent {
    pub fn pid(&self) -> u32 {
        match self {
            MonitorEvent::ProcessStart { pid, .. }
            | MonitorEvent::ProcessEnd { pid, .. }
            | MonitorEvent::DnsQuery { pid, .. }
            | MonitorEvent::NetworkConnect { pid, .. }
            | MonitorEvent::ProcessAccess { pid, .. } => *pid,
        }
    }
}

/// Resource usage of a box process at a moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSample {
    pub time: i64,
    pub pid: u32,
    pub image: String,
    /// Total processor time used so far (user + kernel), in milliseconds.
    pub cpu_ms: u64,
    pub working_set: u64,
    /// The process shows a visible window.
    pub has_window: bool,
}

/// Kind of resource of a Sandboxie trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    /// IPC object (ALPC port of a service, event, section…).
    Ipc,
    Pipe,
    /// RPC binding made by a program (`RpcBindingFromStringBindingW`).
    Rpc,
}

/// A refused access to an IPC object, or an RPC binding, traced by Sandboxie for a
/// program of the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxTrace {
    pub time: i64,
    pub pid: u32,
    pub kind: TraceKind,
    /// Object name (`\RPC Control\…`) or string binding (`ncalrpc:[…]`).
    pub name: String,
    /// Module that made the RPC binding (`BluetoothApis.dll`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Sandboxie redirected the RPC binding to an opened port (`RpcPortBinding`).
    #[serde(default)]
    pub opened: bool,
}

/// Everything collected by the elevated monitor during a test.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorOutput {
    pub box_name: String,
    pub started_at: i64,
    pub finished_at: i64,
    /// The ETW session was running.
    pub etw: bool,
    pub etw_error: Option<String>,
    /// Version of the Sandboxie driver.
    pub sandboxie_version: Option<String>,
    /// Processes seen in the box.
    pub box_pids: Vec<u32>,
    pub events: Vec<MonitorEvent>,
    pub samples: Vec<ResourceSample>,
    /// Number of logical processors, to turn processor time into a percentage.
    pub processors: u32,
    /// Events ignored because the limits were reached.
    pub dropped: u64,
    /// Accesses refused by Sandboxie and RPC bindings of the box programs.
    pub traces: Vec<SandboxTrace>,
}

/// Error reported by the probe.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeError {
    pub code: String,
    pub message: String,
    /// File concerned (archive that could not be read…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Underlying message, without the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Files obtained when no executable was found (relative paths, first ones only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ProbeFile>,
}

/// A file installed in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeFile {
    pub path: String,
    pub size: u64,
}

/// Code of the probe error written when the installation gave no executable to run.
pub const NO_EXECUTABLE: &str = "install_no_executable";

/// Code of the probe error written when the network filter does not block the box: nothing is
/// started.
pub const NETWORK_NOT_BLOCKED: &str = "network_not_blocked";

/// Address that the probe tries to reach to check that the box is blocked. It belongs to the
/// range kept for documentation (RFC 5737): no program has a reason to reach it.
pub const BLOCK_CHECK: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 443);

/// State of the network filter of a test, written by `gd-probe filter`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterState {
    pub active: bool,
    /// It was turned off during the test: the programs of the box were stopped at once.
    pub lost: bool,
    /// Why it could not be turned on.
    pub error: Option<String>,
}

/// Outcome of the installation performed by the probe in the box.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeInstall {
    /// Installation steps (`zip+inno_setup`).
    pub steps: String,
    pub interactive: bool,
    /// Main executable launched after the installation.
    pub executable: Option<String>,
    pub ambiguous: bool,
    /// Archives that gave nothing to install (file names).
    pub skipped: Vec<String>,
    /// Side files of the folders wrapping the game, not copied.
    pub dropped: Vec<String>,
    /// The folder inside wrapping folders held no program: the whole download was kept.
    pub root_kept: bool,
}

/// Name of the file, next to the probe result, through which the application asks the probe
/// to end the execution phase. It holds the [`RunEndReason`].
pub const FINISH_FILE: &str = "finish";

/// Why the execution phase ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEndReason {
    /// The planned duration elapsed.
    DurationElapsed,
    /// No program of the game was left running in the box.
    AllProcessesExited,
    /// The user asked to finish the test.
    FinishRequested,
}

impl RunEndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DurationElapsed => "duration_elapsed",
            Self::AllProcessesExited => "all_processes_exited",
            Self::FinishRequested => "finish_requested",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::DurationElapsed,
            Self::AllProcessesExited,
            Self::FinishRequested,
        ]
        .into_iter()
        .find(|reason| reason.as_str() == text.trim())
    }
}

/// Event of the game seen by the probe during the execution phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameEvent {
    /// A program of the game ended, with its exit code.
    Exit {
        time: i64,
        pid: u32,
        image: String,
        code: u32,
    },
    /// A window of the program stopped responding. Windows says so after 5 seconds
    /// without processing messages: `time` is set 5 seconds before it was seen.
    HangStart { time: i64, pid: u32, image: String },
    /// The window answers again.
    HangEnd { time: i64, pid: u32 },
    /// The program showed no visible window 20 seconds after it was first seen.
    NoWindow { time: i64, pid: u32, image: String },
    /// The program showed a message box.
    Message {
        time: i64,
        pid: u32,
        image: String,
        title: String,
        text: String,
    },
}

impl GameEvent {
    pub fn time(&self) -> i64 {
        match self {
            GameEvent::Exit { time, .. }
            | GameEvent::HangStart { time, .. }
            | GameEvent::HangEnd { time, .. }
            | GameEvent::NoWindow { time, .. }
            | GameEvent::Message { time, .. } => *time,
        }
    }
}

/// A window that does not respond this long is captured, and makes the game "hung".
pub const HANG_CAPTURE_MS: i64 = 15_000;
/// A crash or a freeze within this time after the start of the game happens at startup.
pub const STARTUP_MS: i64 = 10_000;
/// The execution phase is extended by a freeze that started at startup, up to this long,
/// so that the game is really observed for the planned duration.
pub const MAX_STARTUP_EXTENSION_MS: i64 = 120_000;

/// Why the probe took a capture (minidump) of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DumpReason {
    /// Its window did not respond for 15 seconds.
    Hung,
    /// It was still hung when the execution phase ended.
    End,
    /// Written by Windows Error Reporting after a crash.
    Crash,
}

/// Capture of a program written by the probe in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeDump {
    pub time: i64,
    pub pid: u32,
    pub image: String,
    pub reason: DumpReason,
    /// Path of the capture, as seen inside the box.
    pub file: String,
    /// Why the capture could not be written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the probe observed of the game itself: ends, hangs, windows and captures.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeDiagnostic {
    pub events: Vec<GameEvent>,
    pub dumps: Vec<ProbeDump>,
    /// A program of the game showed a visible window, other than a message box.
    pub window_seen: bool,
}

/// Result file written by `gd-probe install` (inside the box).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeResult {
    pub version: String,
    pub started_at: i64,
    pub install_started_at: Option<i64>,
    pub install_finished_at: Option<i64>,
    pub install: Option<ProbeInstall>,
    pub install_error: Option<ProbeError>,
    /// The components of Windows the installed game needs, as seen from the box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirements: Option<Requirements>,
    pub run_started_at: Option<i64>,
    pub run_finished_at: Option<i64>,
    pub run_error: Option<String>,
    /// The game was still running at the end of the execution phase.
    pub still_running: bool,
    /// The installer had already started the game: it was observed, not launched again.
    pub opened_by_installer: bool,
    pub end_reason: Option<RunEndReason>,
    /// Ends, hangs and captures of the game during the execution phase.
    pub diagnostic: ProbeDiagnostic,
    pub finished_at: i64,
}

/// Current time in milliseconds since the Unix epoch.
pub use gd_common::time::now_ms;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_reasons_round_trip() {
        for reason in [
            RunEndReason::DurationElapsed,
            RunEndReason::AllProcessesExited,
            RunEndReason::FinishRequested,
        ] {
            assert_eq!(RunEndReason::parse(reason.as_str()), Some(reason));
            assert_eq!(
                serde_json::to_string(&reason).ok(),
                Some(format!("\"{}\"", reason.as_str()))
            );
        }
        assert_eq!(
            RunEndReason::parse("finish_requested\n"),
            Some(RunEndReason::FinishRequested)
        );
        assert_eq!(RunEndReason::parse("later"), None);
    }

    #[test]
    fn events_round_trip() {
        let output = MonitorOutput {
            box_name: "GD_Test_1".into(),
            etw: true,
            events: vec![MonitorEvent::ProcessStart {
                time: 1,
                pid: 10,
                parent_pid: 4,
                image: r"C:\Windows\System32\cmd.exe".into(),
                command_line: "cmd /c echo".into(),
            }],
            ..MonitorOutput::default()
        };
        let text = serde_json::to_string(&output).unwrap();
        assert!(text.contains("\"type\":\"process_start\""));
        let back: MonitorOutput = serde_json::from_str(&text).unwrap();
        assert_eq!(back, output);
        assert_eq!(back.events[0].pid(), 10);
        let probe: ProbeResult = serde_json::from_str("{\"startedAt\":5}").unwrap();
        assert_eq!(probe.started_at, 5);
    }
}
