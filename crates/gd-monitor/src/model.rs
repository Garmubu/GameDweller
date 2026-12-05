//! Data exchanged between the probe, the collector and the application.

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
}

/// Error reported by the probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeError {
    pub code: String,
    pub message: String,
}

/// Outcome of the installation performed by the probe in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeInstall {
    /// Installation steps (`zip+inno_setup`).
    pub steps: String,
    pub interactive: bool,
    /// Main executable launched after the installation.
    pub executable: Option<String>,
    pub ambiguous: bool,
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
    pub run_started_at: Option<i64>,
    pub run_finished_at: Option<i64>,
    pub run_error: Option<String>,
    /// The game was still running at the end of the execution phase.
    pub still_running: bool,
    pub finished_at: i64,
}

/// Current time in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
