//! Validation of the Sandboxie Classic settings used by GameDweller, on a real Windows
//! machine (run by the `sandboxie` workflow on GitHub Actions).
//!
//! Usage: `cargo run -p gd-sandbox --example validate -- <installer.exe> <sandboxie.json>`
//!
//! Installs Sandboxie if needed, creates a test box with the GameDweller configuration,
//! checks file and registry redirection, Internet blocking, read-only access to the
//! download, simulated administrator rights, process listing and box removal, then
//! writes a report (also to the GitHub step summary when available).

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use gd_sandbox::api::{MonitorRead, SbieApi, monitor};
use gd_sandbox::control::TERMINATED_AT_START;
use gd_sandbox::install::{self, InstallerPin};
use gd_sandbox::{BoxConfig, Sandboxie, StartOptions};

const BOX_NAME: &str = "GD_Test_900";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    /// The check must pass.
    Required,
    /// The result is reported for information.
    Info,
}

struct Report {
    lines: Vec<String>,
    failures: usize,
}

impl Report {
    fn check(&mut self, level: Level, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        let mark = match (ok, level) {
            (true, _) => "PASS",
            (false, Level::Required) => "FAIL",
            (false, Level::Info) => "INFO",
        };
        if !ok && level == Level::Required {
            self.failures += 1;
        }
        let line = format!("| {mark} | {name} | {detail} |");
        println!("{line}");
        self.lines.push(line);
    }
}

/// Runs a program in the box and returns the exit code reported through `Start.exe`,
/// starting it again when Sandboxie terminated it at start.
fn run_boxed(
    sandboxie: &Sandboxie,
    program: &str,
    arguments: &[&str],
) -> Result<i32, Box<dyn Error>> {
    let mut code = -1;
    for _ in 0..3 {
        let started = Instant::now();
        code = run_boxed_once(sandboxie, program, arguments)?;
        if code != TERMINATED_AT_START || started.elapsed() > Duration::from_secs(10) {
            return Ok(code);
        }
        println!("{program} was terminated at start, retrying");
        std::thread::sleep(Duration::from_secs(3));
    }
    Ok(code)
}

fn run_boxed_once(
    sandboxie: &Sandboxie,
    program: &str,
    arguments: &[&str],
) -> Result<i32, Box<dyn Error>> {
    let arguments: Vec<String> = arguments.iter().map(|value| (*value).to_owned()).collect();
    let mut child = sandboxie.start_in_box(
        BOX_NAME,
        Path::new(program),
        &arguments,
        StartOptions {
            wait: true,
            hide_window: false,
        },
    )?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(-1));
        }
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            return Err("the boxed program did not finish in time".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn run_host(program: &str, arguments: &[&str]) -> i32 {
    Command::new(program)
        .args(arguments)
        .output()
        .map(|output| output.status.code().unwrap_or(-1))
        .unwrap_or(-1)
}

/// The service writes its log in UTF-16 (little endian) or in UTF-8.
fn decode_log(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE])
        || bytes.iter().skip(1).step_by(2).take(64).all(|b| *b == 0);
    if utf16 && bytes.len() >= 2 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .filter(|unit| *unit != 0xFEFF)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let installer = PathBuf::from(args.next().ok_or("missing installer path")?);
    let pin: InstallerPin = install::read_pin(Path::new(&args.next().ok_or("missing pin path")?))?;
    let mut report = Report {
        lines: Vec::new(),
        failures: 0,
    };

    let mut status = install::detect();
    if !status.installed {
        println!("Installing Sandboxie Classic {}", pin.version);
        status = install::install(&installer, &pin, Duration::from_secs(600))?;
    }
    report.check(
        Level::Required,
        "Sandboxie installed and service running",
        status.is_ready(),
        format!(
            "{:?} {} in {}",
            status.edition,
            status.version.clone().unwrap_or_default(),
            status
                .root
                .as_ref()
                .map(|root| root.display().to_string())
                .unwrap_or_default()
        ),
    );
    let root = status.root.clone().ok_or("Sandboxie folder not found")?;
    let helper = std::env::current_exe()?
        .with_file_name("box_helper.exe")
        .display()
        .to_string();
    let sandboxie = Sandboxie::new(&root);

    // Long folder names: Sandboxie does not resolve short (8.3) names.
    let work = gd_sandbox::control::long_path(&std::env::temp_dir()).join("gd-sandbox-validation");
    let _ = std::fs::remove_dir_all(&work);
    let boxes = work.join("boxes");
    let download = work.join("download");
    std::fs::create_dir_all(&boxes)?;
    std::fs::create_dir_all(&download)?;
    std::fs::write(download.join("data.txt"), b"downloaded data")?;

    // Sandboxie messages written to a file by the service (read for each message).
    let service_key = r"HKLM\SYSTEM\CurrentControlSet\Services\SbieSvc";
    let message_log = work.join("sandboxie.log");
    let log_value = format!(
        "2;{}",
        gd_sandbox::control::long_path(&work)
            .join("sandboxie.log")
            .display()
    );
    let log_enabled = run_host(
        "reg.exe",
        &[
            "add",
            service_key,
            "/v",
            "LogFile",
            "/t",
            "REG_SZ",
            "/d",
            &log_value,
            "/f",
        ],
    ) == 0;

    let config = BoxConfig {
        root: boxes.clone(),
        read_only: vec![download.clone()],
        block_internet: true,
    };
    sandboxie.create_box(BOX_NAME, &config)?;
    let box_folder = config.box_folder(BOX_NAME);
    report.check(
        Level::Required,
        "Box created with SbieIni.exe",
        true,
        BOX_NAME,
    );

    // Templates written in the box: they must exist in the Templates.ini of this version
    // (a missing template is silently ignored by Sandboxie).
    let templates_ini = std::fs::read(root.join("Templates.ini"))
        .map(|bytes| decode_log(&bytes))
        .unwrap_or_default();
    let written = sandboxie.query(BOX_NAME, "Template").unwrap_or_default();
    let missing: Vec<&str> = gd_sandbox::config::TEMPLATES
        .iter()
        .copied()
        .filter(|name| {
            !templates_ini.contains(&format!("[Template_{name}]"))
                || !written.lines().any(|line| line.trim() == *name)
        })
        .collect();
    report.check(
        Level::Required,
        "Templates of the box exist in Templates.ini and are written",
        missing.is_empty(),
        format!(
            "written {:?}, missing {missing:?}",
            written.lines().collect::<Vec<_>>()
        ),
    );

    // Diagnostics: exit code propagation and window options.
    let mut plain = sandboxie.start_in_box(
        BOX_NAME,
        Path::new("cmd.exe"),
        &["/c".to_owned(), "exit 5".to_owned()],
        StartOptions {
            wait: true,
            hide_window: false,
        },
    )?;
    let plain_code = plain.wait()?.code().unwrap_or(-1);
    let hidden_code = run_boxed(&sandboxie, "cmd.exe", &["/c", "exit 5"])?;
    let console_write = run_boxed(
        &sandboxie,
        "cmd.exe",
        &[
            "/c",
            &format!(
                "echo boxed> \"{}\"",
                system_root().join("gd_console.txt").display()
            ),
        ],
    )?;
    report.check(
        Level::Info,
        "Console programs can write in the box",
        console_write == 0,
        format!("exit {console_write}"),
    );
    report.check(
        Level::Info,
        "Exit code of a boxed program is returned by Start.exe /wait",
        plain_code == 5 && hidden_code == 5,
        format!("visible {plain_code}, hidden {hidden_code}"),
    );

    // File redirection.
    let marker = system_root().join("gd_validation.txt");
    let code = run_boxed(
        &sandboxie,
        &helper,
        &["write-file", &marker.display().to_string()],
    )?;
    let redirected = box_folder
        .join("drive")
        .join("C")
        .join("Windows")
        .join("gd_validation.txt");
    report.check(
        Level::Required,
        "Write to the Windows folder is redirected into the box",
        code == 0 && !marker.exists() && redirected.is_file(),
        format!(
            "exit {code}, real file {}, boxed copy {}",
            marker.exists(),
            redirected.is_file()
        ),
    );

    let mut tree = Vec::new();
    let mut stack = vec![box_folder.clone()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path.clone());
                }
                if let Ok(relative) = path.strip_prefix(&box_folder) {
                    tree.push(relative.display().to_string());
                }
            }
        }
    }
    tree.sort();
    tree.truncate(40);
    println!("Box folder content: {tree:?}");

    // Registry redirection (HKLM, possible thanks to the simulated administrator rights).
    let key = r"HKLM\SOFTWARE\GameDwellerValidation";
    let code = run_boxed(
        &sandboxie,
        &helper,
        &["write-registry", r"SOFTWARE\GameDwellerValidation"],
    )?;
    let real_key = run_host("reg.exe", &["query", key]) == 0;
    report.check(
        Level::Required,
        "HKLM write is redirected into the box hive",
        code == 0 && !real_key && box_folder.join("RegHive").is_file(),
        format!(
            "exit {code}, real key {real_key}, RegHive {}",
            box_folder.join("RegHive").is_file()
        ),
    );

    // Simulated administrator rights.
    let code = run_boxed(
        &sandboxie,
        "powershell.exe",
        &[
            "-NoProfile",
            "-Command",
            "if (([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { exit 0 } else { exit 7 }",
        ],
    )?;
    report.check(
        Level::Info,
        "Programs see administrator rights (FakeAdminRights)",
        code == 0,
        format!("exit {code}"),
    );
    let code = run_boxed(
        &sandboxie,
        "cmd.exe",
        &["/c", "whoami /groups | find \"S-1-16-12288\""],
    )?;
    report.check(
        Level::Info,
        "No high integrity level in the box (DropAdminRights)",
        code != 0,
        format!("find exit {code}"),
    );

    // Internet access.
    let host = run_host(&helper, &["connect", "1.1.1.1:443"]);
    let code = run_boxed(&sandboxie, &helper, &["connect", "1.1.1.1:443"])?;
    report.check(
        Level::Required,
        "Internet access is blocked in the box",
        host == 0 && code == 1,
        format!("host exit {host}, box exit {code}"),
    );

    // Read-only access to the download.
    let read = run_boxed(
        &sandboxie,
        &helper,
        &[
            "read-file",
            &download.join("data.txt").display().to_string(),
        ],
    )?;
    let write = run_boxed(
        &sandboxie,
        &helper,
        &[
            "write-file",
            &download.join("new.txt").display().to_string(),
        ],
    )?;
    report.check(
        Level::Required,
        "The download is readable but cannot be modified",
        read == 0 && !download.join("new.txt").exists(),
        format!("read exit {read}, write exit {write}"),
    );

    // Processes of the box.
    // Started with /wait so that a start terminated by Sandboxie can be noticed and
    // retried; the helper sleeps for a minute.
    let mut sleeper = None;
    for _ in 0..3 {
        let mut child = sandboxie.start_in_box(
            BOX_NAME,
            Path::new(&helper),
            &["sleep".to_owned(), "60".to_owned()],
            StartOptions {
                wait: true,
                hide_window: false,
            },
        )?;
        std::thread::sleep(Duration::from_secs(3));
        match child.try_wait()? {
            None => {
                sleeper = Some(child);
                break;
            }
            Some(status) => {
                println!(
                    "the sleeping helper exited with {:?}, retrying",
                    status.code()
                );
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    }
    let _sleeper = sleeper;
    let pids = sandboxie.list_pids(BOX_NAME)?;
    report.check(
        Level::Required,
        "Start.exe /listpids lists the box programs",
        !pids.is_empty(),
        format!("{pids:?}"),
    );
    match SbieApi::load(&root) {
        Ok(api) => {
            let listed = api.box_processes(BOX_NAME);
            let owner = listed.first().and_then(|pid| api.process_box(*pid));
            report.check(
                Level::Required,
                "SbieDll API: processes and box of a process",
                !listed.is_empty() && owner.as_deref() == Some(BOX_NAME),
                format!("{listed:?}, box {owner:?}, driver {:?}", api.version()),
            );
            let mut cursor = 0u32;
            let mut messages = Vec::new();
            while let Some(message) = api.next_message(&mut cursor) {
                messages.push(format!("SBIE{} {}", message.code, message.text));
                if messages.len() > 200 {
                    break;
                }
            }
            let box_messages: Vec<&String> = messages
                .iter()
                .filter(|text| text.contains(BOX_NAME))
                .collect();
            report.check(
                Level::Info,
                "Sandboxie messages about the box",
                !box_messages.is_empty(),
                format!("{} messages, {box_messages:?}", messages.len()),
            );

            // Resource access monitor: RPC bindings traced with `IpcTrace`, read by the
            // collector to name the service a frozen game waits for.
            let already_running = api.start_monitor();
            let bound = run_boxed(&sandboxie, &helper, &["rpc-bind", "GameDwellerValidation"])?;
            let mut traced = Vec::new();
            let mut entries = 0;
            for _ in 0..20 {
                loop {
                    match api.next_monitor_entry() {
                        MonitorRead::Entry(entry) => {
                            entries += 1;
                            if entry.kind & monitor::TYPE_MASK == monitor::RPC
                                && entry
                                    .parts
                                    .iter()
                                    .any(|part| part.contains("GameDwellerValidation"))
                            {
                                traced.push(entry.parts.join(" | "));
                            }
                        }
                        MonitorRead::Skipped => entries += 1,
                        MonitorRead::Empty => break,
                    }
                }
                if !traced.is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if already_running == Some(false) {
                api.stop_monitor();
            }
            report.check(
                Level::Info,
                "Sandboxie monitor traces the RPC bindings of the box (IpcTrace)",
                already_running.is_some() && !traced.is_empty(),
                format!(
                    "monitor {already_running:?}, helper exit {bound}, {entries} entries, {traced:?}"
                ),
            );
        }
        Err(error) => report.check(
            Level::Required,
            "SbieDll API loaded",
            false,
            error.to_string(),
        ),
    }

    let logged = std::fs::read(&message_log)
        .map(|bytes| decode_log(&bytes))
        .unwrap_or_default();
    println!("Sandboxie log:\n{logged}");
    let box_lines: Vec<&str> = logged
        .lines()
        .filter(|line| line.contains(BOX_NAME))
        .collect();
    report.check(
        Level::Info,
        "Sandboxie messages written to the service log file",
        log_enabled && !box_lines.is_empty(),
        format!("{} lines: {box_lines:?}", logged.lines().count()),
    );
    let _ = run_host("reg.exe", &["delete", service_key, "/v", "LogFile", "/f"]);

    sandboxie.terminate(BOX_NAME)?;
    let stopped = (0..20).any(|_| {
        std::thread::sleep(Duration::from_millis(250));
        sandboxie
            .list_pids(BOX_NAME)
            .is_ok_and(|pids| pids.is_empty())
    });
    report.check(
        Level::Required,
        "Start.exe /terminate stops the box",
        stopped,
        "",
    );

    // Removal.
    sandboxie.remove_box(BOX_NAME, &boxes)?;
    let removed_config = sandboxie
        .query(BOX_NAME, "Enabled")
        .map(|value| value.trim().is_empty())
        .unwrap_or(true);
    std::thread::sleep(Duration::from_secs(2));
    report.check(
        Level::Required,
        "Box content and configuration removed",
        removed_config && !box_folder.exists(),
        format!(
            "config removed {removed_config}, folder exists {}",
            box_folder.exists()
        ),
    );
    let leftovers = sandboxie.leftover_boxes()?;
    report.check(
        Level::Info,
        "No GameDweller box left",
        leftovers.is_empty(),
        format!("{leftovers:?}"),
    );

    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut text = format!(
            "## Sandboxie Classic validation\n\nSandboxie {} ({:?})\n\n| Result | Check | Detail |\n|---|---|---|\n",
            status.version.unwrap_or_default(),
            status.edition
        );
        text.push_str(&report.lines.join("\n"));
        text.push('\n');
        std::fs::write(summary, text)?;
    }
    let _ = std::fs::remove_dir_all(&work);
    if report.failures > 0 {
        return Err(format!("{} required checks failed", report.failures).into());
    }
    println!("All required checks passed");
    Ok(())
}
