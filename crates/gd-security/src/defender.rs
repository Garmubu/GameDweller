//! Microsoft Defender scan through `MpCmdRun.exe` (part of Windows).
//!
//! When Defender is not the active antivirus (or is missing), the step is skipped and
//! reported as unavailable.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum DefenderOutcome {
    /// Defender found no threat.
    Clean,
    /// Defender detected threats (nothing was removed: remediation is disabled).
    Threats { names: Vec<String> },
    /// Defender is missing or not the active antivirus.
    Unavailable { reason: String },
    /// The scan failed.
    Error { message: String },
}

/// Extracts threat names from the `MpCmdRun` output.
pub fn parse_threats(output: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Threat")
            && let Some((label, value)) = rest.split_once(':')
            && label.trim().is_empty()
        {
            let name = value.trim().to_owned();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Candidate locations of `MpCmdRun.exe`, most recent platform first.
pub fn candidate_paths(program_data: Option<&Path>, program_files: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(program_data) = program_data {
        let platform = program_data
            .join("Microsoft")
            .join("Windows Defender")
            .join("Platform");
        if let Ok(entries) = std::fs::read_dir(&platform) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            versions.sort_by_key(|path| std::cmp::Reverse(version_key(path)));
            candidates.extend(versions.into_iter().map(|dir| dir.join("MpCmdRun.exe")));
        }
    }
    if let Some(program_files) = program_files {
        candidates.push(program_files.join("Windows Defender").join("MpCmdRun.exe"));
    }
    candidates
}

fn version_key(path: &Path) -> Vec<u64> {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

#[cfg(windows)]
pub fn scan(path: &Path, timeout: Duration) -> DefenderOutcome {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // HRESULTs returned when the Defender service is not running (another antivirus).
    const INACTIVE_CODES: [u32; 3] = [0x8050_8023, 0x8050_800C, 0x8007_0422];

    let program_data = std::env::var_os("ProgramData").map(PathBuf::from);
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let Some(executable) = candidate_paths(program_data.as_deref(), program_files.as_deref())
        .into_iter()
        .find(|candidate| candidate.is_file())
    else {
        return DefenderOutcome::Unavailable {
            reason: "not_found".into(),
        };
    };

    let mut child = match Command::new(&executable)
        .args(["-Scan", "-ScanType", "3", "-File"])
        .arg(path)
        .arg("-DisableRemediation")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return DefenderOutcome::Error {
                message: error.to_string(),
            };
        }
    };

    // Read the output on another thread so that a full pipe never blocks the scanner.
    let reader = child.stdout.take().map(|mut stdout| {
        std::thread::spawn(move || {
            let mut output = String::new();
            let _ = stdout.read_to_string(&mut output);
            output
        })
    });

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return DefenderOutcome::Error {
                    message: "the Defender scan took too long".into(),
                };
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(500)),
            Err(error) => {
                return DefenderOutcome::Error {
                    message: error.to_string(),
                };
            }
        }
    };
    let output = reader
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let code = status.code().map(|code| code as u32);
    match code {
        Some(0) => DefenderOutcome::Clean,
        Some(2) => DefenderOutcome::Threats {
            names: parse_threats(&output),
        },
        Some(code) if INACTIVE_CODES.contains(&code) => DefenderOutcome::Unavailable {
            reason: "inactive".into(),
        },
        Some(code) => DefenderOutcome::Error {
            message: format!("MpCmdRun exited with code 0x{code:08X}"),
        },
        None => DefenderOutcome::Error {
            message: "MpCmdRun was interrupted".into(),
        },
    }
}

#[cfg(not(windows))]
pub fn scan(_path: &Path, _timeout: Duration) -> DefenderOutcome {
    DefenderOutcome::Unavailable {
        reason: "not_windows".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_threat_names() {
        let output = "Scan starting...\nScan finished.\nScanning C:\\x found 2 threats.\n\n\
            <=====LIST OF DETECTED THREATS=====>\n----- Threat information -----\n\
            Threat                  : Virus:DOS/EICAR_Test_File\nResources               : 1 total\n\
            ----- Threat information -----\nThreat                  : Trojan:Win32/Wacatac.B!ml\n\
            Threat                  : Virus:DOS/EICAR_Test_File\n";
        assert_eq!(
            parse_threats(output),
            ["Virus:DOS/EICAR_Test_File", "Trojan:Win32/Wacatac.B!ml"]
        );
        assert!(parse_threats("Scan finished.\nThreat information").is_empty());
    }

    #[test]
    fn platform_versions_are_sorted() {
        let dir = std::env::temp_dir().join(format!("gd-defender-{}", std::process::id()));
        let platform = dir
            .join("Microsoft")
            .join("Windows Defender")
            .join("Platform");
        for version in ["4.18.2205.7-0", "4.18.23110.3-0", "4.18.2302.7-0"] {
            std::fs::create_dir_all(platform.join(version)).unwrap();
        }
        let candidates = candidate_paths(Some(&dir), Some(Path::new("C:\\Program Files")));
        let names: Vec<String> = candidates
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(names[0].contains("4.18.23110.3-0"));
        assert!(names[1].contains("4.18.2302.7-0"));
        assert!(names[3].ends_with("Windows Defender/MpCmdRun.exe"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
