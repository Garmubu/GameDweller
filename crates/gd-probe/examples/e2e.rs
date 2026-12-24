//! End-to-end check of the isolated test on a real Windows machine (run by the
//! `sandbox-test` workflow on GitHub Actions, where the runner is an administrator).
//!
//! Usage: `e2e <sandboxie installer> <sandboxie.json> <gd-probe.exe> <fake_malware.exe>`,
//! `e2e … <window_game.exe> --scenario hung|crash|normal` or
//! `e2e … <quiet_game.exe> --baseline`.
//!
//! The fake program is "installed" by the probe in a box (a ready-to-play game that is
//! copied), started for the execution phase, observed by the collector, then the box is
//! analysed: the verdict must be "malicious" with the expected detections.
//!
//! With `--scenario`, a fake game with a window is tested instead and the diagnostic of the
//! report is checked: a game that freezes (`hung`), one that crashes at startup (`crash`),
//! one that runs normally (`normal`), or one that queries the Bluetooth service of Windows
//! at startup like a Unity game, with the box as created by GameDweller (`bluetooth`) or
//! without its template `OpenBluetooth` (`bluetooth-closed`).
//!
//! With the scenarios `update…`, a fake game is installed on the machine and an update is
//! applied over it in the box: a patch that changes a file of 200 MB (`update`), the same one
//! when Sandboxie refuses to copy this file (`update-limit`), and a malicious program that
//! takes the place of the game (`update-malware`). The real folder must stay identical, even
//! while the real game runs.
//!
//! With the scenarios `network…`, a fake game tries to reach the Internet while the network is
//! blocked by the filter of Sandboxie instead of the closed devices: nothing goes out
//! (`network`), and the box is stopped at once when something turns the filter off
//! (`network-lost`). `malware-filter` is the malicious program with this filter.
//!
//! With `nwjs-strict` and `nwjs-filter`, the program is the folder of a small NW.js
//! application made like an RPG Maker MV game: its version does not start with the strict
//! blocking, which the report must say, and runs with the filter.
//!
//! With `directx`, the program needs a library of the old DirectX package, which the machine
//! does not have; with `message`, it only shows the message of an Unreal game that lacks
//! Visual C++. The report must name what is missing.
//!
//! With `--baseline`, a program that only waits is tested instead and the registry changes
//! of the box are listed: they are the background noise of every test, used to update
//! `crates/gd-monitor/registry-baseline.toml`.

use std::collections::BTreeMap;
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use gd_common::text::decode_log;
use gd_install::prerequisites::{Lacking, Prerequisite};
use gd_monitor::boxfs::{self, InstalledGame, PathMapping};
use gd_monitor::diagnostic::{Cause, NetworkLink, Outcome};
use gd_monitor::model::{FilterState, MonitorOutput, ProbeResult, SandboxTrace, TraceKind, now_ms};
use gd_monitor::report::IncompleteReason;
use gd_monitor::{AnalysisInput, Phases, SandboxReport};
use gd_sandbox::api::SbieApi;
use gd_sandbox::control::{TERMINATED_AT_START, long_path};
use gd_sandbox::install::{self, InstallerPin};
use gd_sandbox::{BoxConfig, NetworkMode, Sandboxie, StartOptions};

const BOX_NAME: &str = "GD_Test_901";

/// What the tested program does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Malware,
    Hung,
    Crash,
    Normal,
    Bluetooth,
    BluetoothClosed,
    Update,
    UpdateLimit,
    UpdateMalware,
    MalwareFilter,
    Network,
    NetworkLost,
    NwjsStrict,
    NwjsFilter,
    DirectX,
    Message,
}

/// A Bluetooth query that took this long froze the game.
const BLUETOOTH_WAIT_MS: u64 = 10_000;

/// What the end-to-end run saw besides the report.
struct Facts<'a> {
    /// Duration of the Bluetooth query, from the log of the game.
    bluetooth_ms: Option<u64>,
    traces: &'a [SandboxTrace],
    /// Lines of the log of the game that tries to reach the Internet.
    network_log: &'a str,
    /// Time taken to stop the box once the filter was turned off.
    stopped_after: Option<Duration>,
}

impl Scenario {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "malware" => Some(Self::Malware),
            "hung" => Some(Self::Hung),
            "crash" => Some(Self::Crash),
            "normal" => Some(Self::Normal),
            "bluetooth" => Some(Self::Bluetooth),
            "bluetooth-closed" => Some(Self::BluetoothClosed),
            "update" => Some(Self::Update),
            "update-limit" => Some(Self::UpdateLimit),
            "update-malware" => Some(Self::UpdateMalware),
            "malware-filter" => Some(Self::MalwareFilter),
            "network" => Some(Self::Network),
            "network-lost" => Some(Self::NetworkLost),
            "nwjs-strict" => Some(Self::NwjsStrict),
            "nwjs-filter" => Some(Self::NwjsFilter),
            "directx" => Some(Self::DirectX),
            "message" => Some(Self::Message),
            _ => None,
        }
    }

    /// Name of the program in the download: the window game behaves according to it.
    fn program(self) -> &'static str {
        match self {
            Self::Malware | Self::UpdateMalware | Self::MalwareFilter => "FakeGame.exe",
            Self::Network | Self::NetworkLost => "NetworkGame.exe",
            Self::NwjsStrict | Self::NwjsFilter => "Game.exe",
            // `directx` in its name would mark an installer
            Self::DirectX => "OldGame.exe",
            Self::Message => "MessageGame.exe",
            Self::Hung => "HungGame.exe",
            Self::Crash => "FaultyGame.exe",
            Self::Normal | Self::Update | Self::UpdateLimit => "NormalGame.exe",
            Self::Bluetooth | Self::BluetoothClosed => "BluetoothGame.exe",
        }
    }

    /// An update is applied over an installed game.
    fn is_update(self) -> bool {
        matches!(self, Self::Update | Self::UpdateLimit | Self::UpdateMalware)
    }

    fn is_malware(self) -> bool {
        matches!(
            self,
            Self::Malware | Self::UpdateMalware | Self::MalwareFilter
        )
    }

    fn network(self) -> NetworkMode {
        match self {
            Self::MalwareFilter | Self::Network | Self::NetworkLost | Self::NwjsFilter => {
                NetworkMode::Filter
            }
            _ => NetworkMode::Strict,
        }
    }

    /// Duration of the execution phase: long enough for the capture of a frozen window.
    fn run_secs(self) -> u64 {
        match self {
            Self::Hung | Self::NwjsStrict | Self::Message => 35,
            Self::Bluetooth | Self::BluetoothClosed => 45,
            _ => 20,
        }
    }
}

/// Checks the diagnostic of a fake game with a window.
fn check_diagnostic(
    scenario: Scenario,
    report: &SandboxReport,
    facts: &Facts,
    check: &mut dyn FnMut(&str, bool),
    lines: &mut Vec<String>,
) {
    let Some(diagnostic) = &report.diagnostic else {
        check("report has a diagnostic", false);
        return;
    };
    println!("diagnostic: {diagnostic:#?}");
    let synthesis = &diagnostic.synthesis;
    match scenario {
        Scenario::Hung => {
            check("outcome is hung", diagnostic.outcome == Outcome::Hung);
            check(
                "capture summarised with the main thread",
                diagnostic.captures.iter().any(|capture| {
                    capture.content.as_ref().is_some_and(|content| {
                        content
                            .threads
                            .iter()
                            .any(|thread| thread.main && !thread.frames.is_empty())
                    })
                }),
            );
            check(
                "log of the game found with its error line",
                diagnostic.logs.iter().any(|log| {
                    log.path.ends_with("HungGame.log")
                        && log
                            .important
                            .iter()
                            .any(|line| line.text.contains("socket"))
                }),
            );
            check(
                "verdict is incomplete (game hung)",
                report.verdict.as_str() == "incomplete"
                    && report.incomplete == Some(IncompleteReason::GameHung),
            );
            // Depends on when Sandboxie logs the blocked access: for information.
            lines.push(format!(
                "| link with the blocked Internet access (information) | {} |",
                match synthesis.network {
                    NetworkLink::Probable => "probable",
                    NetworkLink::Coincidence => "coincidence",
                    NetworkLink::None => "none",
                }
            ));
            if let Some(thread) = &synthesis.thread {
                lines.push(format!(
                    "| main thread (information) | `{}{}` {} |",
                    thread.module,
                    thread
                        .function
                        .as_ref()
                        .map(|function| format!("!{function}"))
                        .unwrap_or_default(),
                    thread.category.as_deref().unwrap_or("")
                ));
            }
        }
        Scenario::Crash => {
            check("outcome is crashed", diagnostic.outcome == Outcome::Crashed);
            check(
                "exit code 0xC0000005 at startup",
                synthesis.code == Some(0xC000_0005) && synthesis.startup,
            );
            check(
                "verdict is incomplete (game crashed)",
                report.verdict.as_str() == "incomplete"
                    && report.incomplete == Some(IncompleteReason::GameCrashed),
            );
        }
        Scenario::Normal => {
            check(
                "outcome is ran normally",
                diagnostic.outcome == Outcome::RanNormally,
            );
            check(
                "no capture and no log kept",
                diagnostic.captures.is_empty() && diagnostic.logs.is_empty(),
            );
            check(
                "verdict is nothing detected",
                report.verdict.as_str() == "nothing_detected",
            );
        }
        Scenario::Bluetooth | Scenario::BluetoothClosed => {
            let from_bluetooth = |trace: &&SandboxTrace| {
                trace.kind == TraceKind::Rpc
                    && trace
                        .caller
                        .as_deref()
                        .is_some_and(|caller| caller.eq_ignore_ascii_case("BluetoothApis.dll"))
            };
            check(
                "RPC binding of the game read from the Sandboxie monitor",
                facts.traces.iter().any(|trace| {
                    trace.kind == TraceKind::Rpc
                        && trace
                            .caller
                            .as_deref()
                            .is_some_and(|caller| caller.eq_ignore_ascii_case("BluetoothGame.exe"))
                }),
            );
            // The template opens the service only when Sandboxie can resolve its port, which
            // needs the Bluetooth service of the machine.
            let opened = facts
                .traces
                .iter()
                .filter(from_bluetooth)
                .any(|trace| trace.opened);
            // No log: the query never returned before the end of the test.
            let waited = facts.bluetooth_ms.is_none_or(|ms| ms >= BLUETOOTH_WAIT_MS);
            lines.push(format!(
                "| Bluetooth query (information) | {} |",
                facts
                    .bluetooth_ms
                    .map_or("no answer before the end".to_owned(), |ms| format!(
                        "{ms} ms"
                    ))
            ));
            lines.push(format!(
                "| port of the Bluetooth service opened by the template (information) | {opened} |"
            ));
            if scenario == Scenario::Bluetooth && opened {
                check(
                    "Bluetooth query answered within 10 s (template OpenBluetooth)",
                    !waited,
                );
                check(
                    "outcome is ran normally",
                    diagnostic.outcome == Outcome::RanNormally,
                );
            } else if waited {
                check(
                    "outcome is a hang or a stall",
                    matches!(diagnostic.outcome, Outcome::Hung | Outcome::Stalled),
                );
                check(
                    "main thread waits in a restriction of the sandbox (sandbox_ipc)",
                    synthesis
                        .thread
                        .as_ref()
                        .is_some_and(|thread| thread.category.as_deref() == Some("sandbox_ipc")),
                );
                check(
                    "Bluetooth service named",
                    synthesis
                        .service
                        .as_ref()
                        .is_some_and(|service| service.id.as_deref() == Some("bthserv")),
                );
            } else {
                lines.push(
                    "| wait for the Bluetooth service (information) | not reproduced on this runner |"
                        .to_owned(),
                );
            }
        }
        Scenario::Update => {
            check(
                "outcome is ran normally",
                diagnostic.outcome == Outcome::RanNormally,
            );
            check(
                "verdict is nothing detected",
                report.verdict.as_str() == "nothing_detected",
            );
            check(
                "file of 200 MB changed and file added in the box",
                report
                    .game_changes
                    .as_ref()
                    .is_some_and(|changes| changes.modified == 1 && changes.added == 1),
            );
            check(
                "the game of the box was started, not the one of the machine",
                report
                    .probe
                    .as_ref()
                    .is_some_and(|probe| !probe.opened_by_installer),
            );
        }
        Scenario::UpdateLimit => {
            check(
                "message SBIE2102 read",
                report
                    .files_too_large
                    .iter()
                    .any(|name| name.contains(BIG_FILE)),
            );
            check(
                "verdict is incomplete (file too large)",
                report.verdict.as_str() == "incomplete"
                    && report.incomplete == Some(IncompleteReason::FileTooLarge),
            );
        }
        Scenario::Network => {
            let attempts = facts.network_log.matches(" tcp ").count();
            lines.push(format!(
                "| attempts of the game (information) | {attempts} |"
            ));
            check(
                "no connection, datagram or name resolution got through",
                attempts >= 5 && !facts.network_log.contains("OPEN"),
            );
            let reached = |target: &str| {
                report
                    .network
                    .iter()
                    .any(|attempt| attempt.process == "NetworkGame.exe" && attempt.target == target)
            };
            check(
                "destination of the connections recorded",
                reached("1.1.1.1"),
            );
            check("name looked for recorded", reached("example.com"));
            check(
                "outcome is ran normally",
                diagnostic.outcome == Outcome::RanNormally,
            );
        }
        Scenario::NetworkLost => {
            let open = facts.network_log.matches("OPEN").count();
            lines.push(format!(
                "| attempts that got through before the stop (information) | {open} |"
            ));
            check(
                "programs of the box stopped within 2 s",
                facts
                    .stopped_after
                    .is_some_and(|elapsed| elapsed < Duration::from_secs(2)),
            );
            if let Some(elapsed) = facts.stopped_after {
                lines.push(format!("| box stopped after (information) | {elapsed:?} |"));
            }
            // the verdict keeps what was detected before: a direct connection to an address
            check(
                "test is incomplete (filter turned off)",
                report.incomplete == Some(IncompleteReason::FilterLost),
            );
        }
        Scenario::NwjsStrict => {
            check(
                "engine recognised",
                diagnostic.synthesis.engine.as_deref() == Some("rpgmaker_mv"),
            );
            check(
                "the report says that the blocking of the network is the likely cause",
                report.network_suspected
                    && report.incomplete == Some(IncompleteReason::NetworkBlocked),
            );
        }
        Scenario::NwjsFilter => {
            check(
                "outcome is ran normally",
                diagnostic.outcome == Outcome::RanNormally,
            );
            check(
                "verdict is nothing detected",
                report.verdict.as_str() == "nothing_detected",
            );
        }
        Scenario::DirectX | Scenario::Message => {
            let missing = match scenario {
                Scenario::DirectX => Prerequisite::DirectX,
                _ => Prerequisite::VisualCppX64,
            };
            check(
                "the missing component is named",
                diagnostic.synthesis.cause == Some(Cause::Prerequisite(Lacking::missing(missing))),
            );
            check(
                "verdict is incomplete (game not started)",
                report.verdict.as_str() == "incomplete"
                    && report.incomplete == Some(IncompleteReason::NotStarted),
            );
            // no message of Windows waits for an answer that nobody gives
            check(
                "a missing library ends the game at once",
                scenario != Scenario::DirectX || synthesis.code == Some(0xC000_0135),
            );
        }
        Scenario::Malware | Scenario::UpdateMalware | Scenario::MalwareFilter => {}
    }
}

/// File of the installed game changed in place by the fake patch.
const BIG_FILE: &str = "big.pak";
const BIG_FILE_SIZE: usize = 200 * 1024 * 1024;

/// The game installed on the machine before its update is tested, and its folder.
struct InstalledFake {
    before: BTreeMap<String, u64>,
    /// The real game, played during the test.
    playing: Option<Child>,
}

/// Digest of each file of a folder.
fn digests(folder: &Path) -> BTreeMap<String, u64> {
    gd_install::fsops::list_tree(folder, &[])
        .into_iter()
        .map(|(path, _)| {
            let mut hasher = DefaultHasher::new();
            std::fs::read(&path).unwrap_or_default().hash(&mut hasher);
            let relative = path.strip_prefix(folder).unwrap_or(&path);
            (
                relative.to_string_lossy().replace('\\', "/"),
                hasher.finish(),
            )
        })
        .collect()
}

/// Installs the fake game on the machine and prepares its update in the download folder:
/// `fake` is the program given on the command line, the others are built beside it.
fn install_fake(
    scenario: Scenario,
    fake: &Path,
    source: &Path,
    target: &Path,
) -> Result<InstalledFake, Box<dyn Error>> {
    std::fs::create_dir_all(target)?;
    std::fs::write(target.join(BIG_FILE), vec![5u8; BIG_FILE_SIZE])?;
    let game = target.join(scenario.program());
    let mut playing = None;
    if scenario == Scenario::UpdateMalware {
        std::fs::copy(fake.with_file_name("quiet_game.exe"), &game)?;
        std::fs::copy(fake, source.join(scenario.program()))?;
    } else {
        std::fs::copy(fake, &game)?;
        std::fs::copy(
            fake.with_file_name("fake_patch.exe"),
            source.join("Patch_v2.exe"),
        )?;
        std::fs::write(
            source.join("target.txt"),
            target.join(BIG_FILE).display().to_string(),
        )?;
        if scenario == Scenario::Update {
            playing = Some(Command::new(&game).spawn()?);
        }
    }
    Ok(InstalledFake {
        before: digests(target),
        playing,
    })
}

/// Text of a log written by the game in the box.
fn read_game_log(folder: &Path, name: &str, depth: usize) -> Option<String> {
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|file| file == name) {
            return std::fs::read_to_string(path).ok();
        }
        if depth > 0
            && path.is_dir()
            && let Some(found) = read_game_log(&path, name, depth - 1)
        {
            return Some(found);
        }
    }
    None
}

/// Folder levels of the box searched for the logs.
const LOG_DEPTH: usize = 12;

/// Duration of the Bluetooth query written by the game in its log, found in the box.
fn bluetooth_ms(box_folder: &Path) -> Option<u64> {
    let text = read_game_log(box_folder, "BluetoothGame.log", LOG_DEPTH)?;
    let rest = text.split("took ").nth(1)?;
    rest.split(' ').next()?.parse().ok()
}

/// The program that keeps the network filter on during the test.
struct FilterGuard {
    child: Child,
    state: PathBuf,
    stop: PathBuf,
}

impl FilterGuard {
    fn start(probe: &Path, root: &Path, folder: &Path) -> Result<Self, Box<dyn Error>> {
        let state = folder.join("filter.json");
        let stop = folder.join("filter-stop");
        let child = Command::new(probe)
            .args(["filter", "--box", BOX_NAME, "--sandboxie"])
            .arg(root)
            .arg("--state")
            .arg(&state)
            .arg("--stop")
            .arg(&stop)
            .arg("--previous")
            .arg(folder.join("previous"))
            .args(["--parent", &std::process::id().to_string()])
            .spawn()?;
        let guard = Self { child, state, stop };
        let deadline = Instant::now() + Duration::from_secs(20);
        while guard.read().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("network filter: {:?}", guard.read());
        Ok(guard)
    }

    fn read(&self) -> Option<FilterState> {
        read_json(&self.state)
    }

    fn finish(mut self) -> Result<Option<FilterState>, Box<dyn Error>> {
        std::fs::write(&self.stop, b"stop")?;
        println!("end of the network filter: {:?}", self.child.wait()?);
        Ok(self.read())
    }
}

/// Turns the filter off as another program would, and returns how long the box survived.
fn turn_filter_off(sandboxie: &Sandboxie) -> Result<Duration, Box<dyn Error>> {
    let api = SbieApi::load(sandboxie.root())?;
    println!("programs of the box: {:?}", api.box_processes(BOX_NAME));
    Command::new(sandboxie.sbieini_exe())
        .args(["set", "GlobalSettings", "NetworkEnableWFP", ""])
        .status()?;
    let started = Instant::now();
    api.apply_global_settings()?;
    while !api.box_processes(BOX_NAME).is_empty() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(started.elapsed())
}

/// Lists the registry changes of a test of a program that does nothing.
fn print_baseline(input: &AnalysisInput) -> Result<(), Box<dyn Error>> {
    let mut lines: Vec<String> = input
        .registry
        .iter()
        .filter(|entry| entry.changed)
        .map(|entry| {
            let key = gd_monitor::registry::generalize_sids(&entry.key);
            match &entry.value {
                Some(value) => format!(
                    "{key} | {value} | {}",
                    entry.data.chars().take(80).collect::<String>()
                ),
                None => format!("{key} | (key)"),
            }
        })
        .collect();
    lines.sort();
    lines.dedup();
    let text = format!(
        "## Registry changes of a quiet program ({} entries)\n\n```\n{}\n```\n",
        lines.len(),
        lines.join("\n")
    );
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        std::fs::write(summary, &text)?;
    }
    println!("{text}");
    if let Some(error) = &input.registry_error {
        println!("registry error: {error}");
    }
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let baseline = args.iter().any(|arg| arg == "--baseline");
    args.retain(|arg| arg != "--baseline");
    let mut scenario = Scenario::Malware;
    if let Some(index) = args.iter().position(|arg| arg == "--scenario") {
        let value = args.get(index + 1).cloned().unwrap_or_default();
        scenario = Scenario::parse(&value).ok_or(format!("unknown scenario `{value}`"))?;
        args.drain(index..(index + 2).min(args.len()));
    }
    let [installer, pin, probe, fake] = args.as_slice() else {
        return Err(
            "usage: e2e <installer> <sandboxie.json> <gd-probe.exe> <program.exe> \
             [--baseline | --scenario hung|crash|normal|bluetooth|update|network|nwjs-strict…]"
                .into(),
        );
    };
    let pin: InstallerPin = install::read_pin(Path::new(pin))?;
    let mut status = install::detect();
    if !status.installed {
        status = install::install(Path::new(installer), &pin, Duration::from_secs(600))?;
    }
    let root = status.root.clone().ok_or("Sandboxie folder not found")?;
    let sandboxie = Sandboxie::new(&root);
    let probe = long_path(Path::new(probe));

    // Outside the user temporary folder, where a started program is suspicious.
    let temp = std::env::var_os("RUNNER_TEMP").map_or_else(std::env::temp_dir, PathBuf::from);
    let work = long_path(&temp).join("gd-e2e");
    let _ = std::fs::remove_dir_all(&work);
    let source = work.join("download").join("Fake Game");
    let boxes = work.join("boxes");
    let test_dir = work.join("test");
    for dir in [&source, &boxes, &test_dir] {
        std::fs::create_dir_all(dir)?;
    }
    let target = work.join("library").join("Fake Game");
    let mut installed = None;
    if scenario.is_update() {
        installed = Some(install_fake(scenario, Path::new(fake), &source, &target)?);
    } else if Path::new(fake).is_dir() {
        for (file, _) in gd_install::fsops::list_tree(Path::new(fake), &[]) {
            let copy = source.join(file.strip_prefix(fake)?);
            std::fs::create_dir_all(copy.parent().unwrap_or(&source))?;
            std::fs::copy(&file, copy)?;
        }
    } else {
        std::fs::copy(fake, source.join(scenario.program()))?;
        std::fs::write(source.join("data.pak"), vec![7u8; 4096])?;
    }

    let config = BoxConfig {
        root: boxes.clone(),
        read_only: vec![source.clone()],
        network: scenario.network(),
        copy_limit_kb: installed.is_some().then_some(match scenario {
            Scenario::UpdateLimit => BIG_FILE_SIZE as u64 / 1024 / 2,
            _ => BIG_FILE_SIZE as u64 / 1024 + 1,
        }),
    };
    sandboxie.create_box(BOX_NAME, &config)?;
    if scenario == Scenario::BluetoothClosed {
        // The box as before version 0.2.6: the Bluetooth service stays closed.
        Command::new(sandboxie.root().join("SbieIni.exe"))
            .args(["delete", BOX_NAME, "Template", "OpenBluetooth"])
            .status()?;
        println!(
            "templates of the box: {:?}",
            sandboxie.query(BOX_NAME, "Template")?
        );
    }
    let box_folder = long_path(&boxes).join(BOX_NAME);

    let guard = match scenario.network() {
        NetworkMode::Filter => Some(FilterGuard::start(&probe, &root, &test_dir)?),
        NetworkMode::Strict => None,
    };

    // Collector (the runner already has administrator rights).
    let output_path = test_dir.join("monitor.json");
    let ready_path = test_dir.join("ready.json");
    let stop_path = test_dir.join("stop");
    let log_path = test_dir.join("sandboxie.log");
    let mut monitor = Command::new(&probe)
        .args(["monitor", "--box", BOX_NAME, "--sandboxie"])
        .arg(&root)
        .arg("--output")
        .arg(&output_path)
        .arg("--ready")
        .arg(&ready_path)
        .arg("--stop")
        .arg(&stop_path)
        .arg("--log")
        .arg(&log_path)
        .args(["--max-secs", "900"])
        .args(["--network", scenario.network().as_str()])
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready_path.is_file() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
    }
    println!(
        "collector ready: {}",
        std::fs::read_to_string(&ready_path).unwrap_or_default()
    );

    // Probe in the box.
    let run_secs = scenario.run_secs();
    let mut phases = Phases {
        install_timeout_secs: 300,
        run_secs,
        idle_secs: 15,
        started_at: now_ms(),
        ..Phases::default()
    };
    let result_in_box = PathBuf::from(r"C:\gd-probe-901\result.json");
    let mut arguments: Vec<String> = [
        "install",
        "--source",
        &source.display().to_string(),
        "--target",
        &target.display().to_string(),
        "--work",
        &work.join("library").join(".work").display().to_string(),
        "--title",
        "Fake Game",
        "--result",
        &result_in_box.display().to_string(),
        "--install-timeout",
        "300",
        "--run-secs",
        &run_secs.to_string(),
        "--sandboxie",
        &root.display().to_string(),
        "--network",
        scenario.network().as_str(),
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    if installed.is_some() {
        arguments
            .extend(["--scope", "overlay", "--executable", scenario.program()].map(str::to_owned));
    }
    let result_on_host = box_folder
        .join("drive")
        .join("C")
        .join("gd-probe-901")
        .join("result.json");
    let mut stopped_after = None;
    let mut finished = None;
    for _ in 0..3 {
        let mut child = sandboxie.start_in_box(
            BOX_NAME,
            &probe,
            &arguments,
            StartOptions {
                wait: true,
                hide_window: false,
            },
        )?;
        let started = Instant::now();
        let code = loop {
            if let Some(status) = child.try_wait()? {
                break status.code();
            }
            if started.elapsed() > Duration::from_secs(600) {
                let _ = child.kill();
                break None;
            }
            // 8 seconds after the start of the game
            if scenario == Scenario::NetworkLost
                && stopped_after.is_none()
                && read_json::<ProbeResult>(&result_on_host)
                    .and_then(|result| result.run_started_at)
                    .is_some_and(|start| now_ms() - start > 8_000)
            {
                stopped_after = Some(turn_filter_off(&sandboxie)?);
            }
            std::thread::sleep(Duration::from_millis(500));
        };
        println!("probe exited with {code:?} after {:?}", started.elapsed());
        if code == Some(TERMINATED_AT_START) && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        finished = Some(code);
        break;
    }
    let probe_result: Option<ProbeResult> = read_json(&result_on_host);
    println!("probe result: {probe_result:?} (exit {finished:?})");
    if let Some(result) = &probe_result {
        phases.install_started_at = result.install_started_at;
        phases.install_finished_at = result.install_finished_at;
        phases.run_started_at = result.run_started_at;
        phases.run_finished_at = result.run_finished_at;
    }

    phases.idle_started_at = Some(now_ms());
    std::thread::sleep(Duration::from_secs(15));
    phases.idle_finished_at = Some(now_ms());

    sandboxie.terminate(BOX_NAME)?;
    let mut filter = None;
    let mut filter_is_off = None;
    if let Some(guard) = guard {
        filter = guard.finish()?;
        filter_is_off = Some(!SbieApi::load(&root)?.is_filter_active());
    }
    std::fs::write(&stop_path, b"stop")?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while monitor.try_wait()?.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = monitor.kill();
    phases.finished_at = now_ms();
    let monitor_output: Option<MonitorOutput> = read_json(&output_path);
    if let Some(output) = &monitor_output {
        println!(
            "collector: etw {} ({:?}), {} box processes, {} events, {} samples",
            output.etw,
            output.etw_error,
            output.box_pids.len(),
            output.events.len(),
            output.samples.len()
        );
    }

    let messages = std::fs::read(&log_path)
        .map(|bytes| {
            boxfs::parse_log(
                &decode_log(&bytes),
                BOX_NAME,
                gd_common::win::local_offset_ms(),
            )
        })
        .unwrap_or_default();
    let mut registry = Err(String::new());
    for _ in 0..10 {
        registry = gd_monitor::hive::read_box_registry_copy(&box_folder, &test_dir.join("hive"));
        if registry.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let input = AnalysisInput {
        box_name: BOX_NAME.to_owned(),
        box_folder: box_folder.clone(),
        mapping: PathMapping {
            user_profile: std::env::var("USERPROFILE").ok(),
            all_users: std::env::var("ALLUSERSPROFILE").ok(),
        },
        ignored_paths: vec![r"C:\gd-probe-901".to_owned()],
        sandboxie_version: monitor_output
            .as_ref()
            .and_then(|output| output.sandboxie_version.clone()),
        monitor: monitor_output,
        probe: probe_result.clone(),
        messages,
        registry_error: registry.as_ref().err().cloned(),
        registry: registry.unwrap_or_default(),
        phases,
        game_folders: vec![target.display().to_string(), source.display().to_string()],
        game_title: "Fake Game".to_owned(),
        installed_game: installed.as_ref().map(|game| InstalledGame {
            folder: target.display().to_string(),
            files: game.before.keys().cloned().collect(),
            changed: false,
        }),
        network: scenario.network(),
        filter,
        ..AnalysisInput::default()
    };
    if baseline {
        let _ = sandboxie.remove_box(BOX_NAME, &boxes);
        let _ = std::fs::remove_dir_all(&work);
        return print_baseline(&input);
    }
    let report = gd_monitor::analyze(&input, &gd_monitor::embedded_rules()?);
    let bluetooth = bluetooth_ms(&box_folder);
    let network_log = read_game_log(&box_folder, "NetworkGame.log", LOG_DEPTH).unwrap_or_default();
    if !network_log.is_empty() {
        println!("log of the game:\n{network_log}");
    }
    println!("network of the box: {:?}", report.network_attempts);
    let traces = input
        .monitor
        .as_ref()
        .map(|output| output.traces.clone())
        .unwrap_or_default();
    println!("Sandboxie traces of the box: {traces:#?}");
    let rules: Vec<&str> = report.detections.iter().map(|d| d.rule.as_str()).collect();
    println!("verdict: {:?}", report.verdict);
    for detection in &report.detections {
        println!("detection: {} {}", detection.rule, detection.evidence);
    }
    println!("errors: {:?}", report.errors);
    println!(
        "processes: {:?}",
        report
            .processes
            .iter()
            .map(|p| p.command_line.as_str())
            .collect::<Vec<_>>()
    );

    println!("changes of the installed game: {:?}", report.game_changes);
    println!("files too large: {:?}", report.files_too_large);
    let mut intact = None;
    if let Some(mut game) = installed {
        if let Some(playing) = &mut game.playing {
            let _ = playing.kill();
            let _ = playing.wait();
        }
        intact = Some(digests(&target) == game.before);
    }

    let _ = sandboxie.remove_box(BOX_NAME, &boxes);
    let _ = std::fs::remove_dir_all(&work);

    let mut lines = vec![
        format!("## Isolated test end to end ({scenario:?})"),
        String::new(),
        format!("Verdict: `{}`", report.verdict.as_str()),
        String::new(),
        "| Check | Result |".to_owned(),
        "|---|---|".to_owned(),
    ];
    let mut failures = 0;
    let ran = probe_result
        .as_ref()
        .is_some_and(|result| result.install.is_some() && result.run_started_at.is_some());
    let mut results = Vec::new();
    let mut check = |name: &str, ok: bool| {
        if !ok {
            failures += 1;
        }
        results.push(format!("| {name} | {} |", if ok { "PASS" } else { "FAIL" }));
    };
    check("probe installed and started the game", ran);
    if let Some(intact) = intact {
        check("real folder of the game identical to the byte", intact);
    }
    if let Some(is_off) = filter_is_off {
        check("network filter put back as it was", is_off);
    }
    if !scenario.is_malware() {
        let mut information = Vec::new();
        let facts = Facts {
            bluetooth_ms: bluetooth,
            traces: &traces,
            network_log: &network_log,
            stopped_after,
        };
        check_diagnostic(scenario, &report, &facts, &mut check, &mut information);
        lines.append(&mut results);
        lines.append(&mut information);
        return finish(&lines, failures);
    }
    check(
        "verdict is malicious",
        report.verdict.as_str() == "malicious",
    );
    for rule in [
        "run_key",
        "scheduled_task_file",
        "defender_exclusion_command",
        "powershell",
        "network_system_tool",
    ] {
        check(&format!("rule `{rule}` detected"), rules.contains(&rule));
    }
    check(
        "collector recorded events",
        report.collected && report.process_count > 0,
    );
    lines.append(&mut results);
    // Reported for information: the DNS lookup of the game may be refused before the DNS
    // client logs it, and Sandboxie names the blocked program once.
    for rule in ["game_network", "network_indicator"] {
        lines.push(format!(
            "| rule `{rule}` detected (information) | {} |",
            if rules.contains(&rule) { "yes" } else { "no" }
        ));
    }
    println!("network: {:?}", report.network);
    finish(&lines, failures)
}

/// Writes the summary of the checks and fails when one of them failed.
fn finish(lines: &[String], failures: usize) -> Result<(), Box<dyn Error>> {
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(summary)?;
        file.write_all((lines.join("\n") + "\n\n").as_bytes())?;
    }
    println!("{}", lines.join("\n"));
    if failures > 0 {
        return Err(format!("{failures} checks failed").into());
    }
    Ok(())
}
