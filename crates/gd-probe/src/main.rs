//! Sandbox probe used by the "Test" feature.
//!
//! * `gd-probe install …` runs inside the Sandboxie box: it performs the real
//!   installation procedure (`gd-install`, as in production), then launches the detected
//!   main executable for the execution phase (or observes it when the installer already
//!   started it). The phase ends after `--run-secs`, or earlier when the application writes
//!   a [`FINISH_FILE`] next to the result.
//! * `gd-probe monitor …` runs elevated outside the box and records the behaviour of the
//!   box processes (ETW, resource usage, Sandboxie messages).
//! * `gd-probe filter …` keeps the network filter of Sandboxie on during a test that uses it,
//!   and `gd-probe restore-filter …` puts it back after an interrupted one.
//!
//! The probe has no console window; results are written to JSON files.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod filter;
mod own_box;
mod watch;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use gd_install::{InstallMode, InstallRequest, InstallScope, Overlay, prerequisites};
use gd_monitor::model::{
    FINISH_FILE, NETWORK_NOT_BLOCKED, NO_EXECUTABLE, ProbeError, ProbeFile, ProbeInstall,
    ProbeResult, RunEndReason, now_ms,
};
use gd_sandbox::NetworkMode;

use crate::own_box::OwnBox;

/// Time given to a setup program to start the game once it has ended.
const INSTALLER_GAME_WAIT: Duration = Duration::from_secs(10);

/// Files listed when the installation gives no executable.
const MAX_LISTED_FILES: usize = 200;

/// Command line options: `--name value` pairs (repeatable).
struct Options(HashMap<String, Vec<String>>);

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            let Some(name) = arg.strip_prefix("--") else {
                bail!("unexpected argument {arg}");
            };
            let value = args
                .next()
                .with_context(|| format!("missing value for --{name}"))?;
            map.entry(name.to_owned()).or_default().push(value);
        }
        Ok(Options(map))
    }

    fn get(&self, name: &str) -> Result<&str> {
        self.0
            .get(name)
            .and_then(|values| values.last())
            .map(String::as_str)
            .with_context(|| format!("missing --{name}"))
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        self.get(name).map(PathBuf::from)
    }

    fn seconds(&self, name: &str, default: u64) -> u64 {
        self.get(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    fn all(&self, name: &str) -> Vec<String> {
        self.0.get(name).cloned().unwrap_or_default()
    }
}

/// Writes a JSON file through a temporary file, so that readers never see half of it.
fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------
// install (inside the box)
// ---------------------------------------------------------------------------------------

fn install(options: &Options) -> Result<()> {
    let result_path = options.path("result")?;
    let mut result = ProbeResult {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        started_at: now_ms(),
        ..ProbeResult::default()
    };
    write_json(&result_path, &result)?;
    let sandboxie = options.path("sandboxie").ok();
    if options.get("network").ok() == Some(NetworkMode::Filter.as_str())
        && let Err(message) = filter::check_blocked(sandboxie.as_deref())
    {
        result.install_error = Some(ProbeError {
            code: NETWORK_NOT_BLOCKED.to_owned(),
            message,
            ..ProbeError::default()
        });
        result.finished_at = now_ms();
        return write_json(&result_path, &result);
    }

    let request = InstallRequest {
        source: options.path("source")?,
        target: options.path("target")?,
        work_dir: options.path("work")?,
        title: options.get("title")?.to_owned(),
        mode: if options.get("mode").ok() == Some("interactive") {
            InstallMode::Interactive
        } else {
            InstallMode::Silent
        },
        interactive_fallback: true,
        // Administrator rights are simulated by Sandboxie: the manifest request is
        // ignored and no elevation is ever asked.
        allow_elevation: false,
        run_as_invoker: true,
        installer_timeout: Some(Duration::from_secs(options.seconds("install-timeout", 900))),
        excluded: options
            .all("exclude")
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        // A box cannot mount a disc image.
        mount_images: false,
        password: read_password(options),
        // An update goes over the real folder of the game, as seen from the box: no backup.
        scope: if options.get("scope").ok() == Some("overlay") {
            InstallScope::Overlay(Overlay::default())
        } else {
            InstallScope::Complete
        },
    };
    let own_box = OwnBox::of_this_process(sandboxie.as_deref());
    // Executable chosen by the user after a test that found none (relative path).
    let chosen = options
        .get("executable")
        .ok()
        .and_then(|relative| gd_install::fsops::safe_join(&request.target, relative).ok());
    result.install_started_at = Some(now_ms());
    write_json(&result_path, &result)?;
    let outcome = gd_install::install(&request, &gd_install::progress::Silent);
    result.install_finished_at = Some(now_ms());
    let ran_installer = outcome
        .as_ref()
        .is_ok_and(|outcome| outcome.ran_installer());
    let mut game_arguments = None;
    let executable = match outcome {
        Ok(outcome) => {
            let best = chosen
                .filter(|path| path.is_file())
                .or_else(|| outcome.executables.best().map(|exe| exe.path.clone()));
            // those of the installed game, else those of the emulator of an old game
            game_arguments = options
                .get("arguments")
                .ok()
                .map(str::to_owned)
                .or_else(|| {
                    let candidates = &outcome.executables.candidates;
                    let exe = candidates
                        .iter()
                        .find(|exe| Some(&exe.path) == best.as_ref())?;
                    exe.arguments.clone()
                });
            result.install = Some(ProbeInstall {
                steps: outcome.kinds_label(),
                interactive: outcome.interactive,
                executable: best.as_ref().map(|path| path.display().to_string()),
                ambiguous: outcome.executables.ambiguous,
                skipped: outcome.skipped.clone(),
                dropped: outcome.dropped.clone(),
                root_kept: outcome.root_kept,
            });
            if best.is_none() {
                result.install_error = Some(no_executable(&request.target));
            }
            best
        }
        Err(error) => {
            result.install_error = Some(ProbeError {
                code: error.code().to_owned(),
                message: error.to_string(),
                path: error.path().map(|path| path.display().to_string()),
                detail: error.detail(),
                files: Vec::new(),
            });
            None
        }
    };
    result.requirements = executable
        .as_deref()
        .zip(prerequisites::System::current())
        .map(|(executable, system)| {
            prerequisites::requirements(&request.target, executable, &system)
        });
    write_json(&result_path, &result)?;

    if let Some(executable) = executable {
        // A setup program may start the game itself: a second instance would often
        // refuse to start, so the running one is observed instead.
        let wait = if ran_installer {
            INSTALLER_GAME_WAIT
        } else {
            Duration::ZERO
        };
        result.opened_by_installer = game_started_within(&request.target, wait, &own_box);
        result.run_started_at = Some(now_ms());
        write_json(&result_path, &result)?;
        let finish = result_path.with_file_name(FINISH_FILE);
        let duration = Duration::from_secs(options.seconds("run-secs", 180));
        let launched = if result.opened_by_installer {
            Ok(None)
        } else {
            game::launch(&executable, game_arguments.as_deref()).map(Some)
        };
        match launched {
            Ok(launched) => {
                let pid = launched.as_ref().map(game::Launched::pid);
                let captures = watch::captures_folder(&result_path);
                let mut partial = result.clone();
                let (reason, diagnostic) = watch::run_phase(
                    &request.target,
                    &own_box,
                    pid,
                    &finish,
                    duration,
                    &captures,
                    &mut |diagnostic| {
                        partial.diagnostic = diagnostic.clone();
                        let _ = write_json(&result_path, &partial);
                    },
                );
                result.diagnostic = diagnostic;
                let launched_running = game::stop(launched);
                result.still_running =
                    stop_programs_in(&request.target, &own_box) || launched_running;
                result.end_reason = Some(reason);
            }
            Err(error) => result.run_error = Some(format!("{error:#}")),
        }
        result.run_finished_at = Some(now_ms());
    }
    result.finished_at = now_ms();
    write_json(&result_path, &result)
}

/// Password of the protected archives, given by the application in a file of the work
/// folder (never on the command line), deleted as soon as it is read.
fn read_password(options: &Options) -> Option<gd_install::ArchivePassword> {
    let path = options.path("password-file").ok()?;
    let password = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    password
        .map(|password| password.trim_end_matches(['\r', '\n']).to_owned())
        .filter(|password| !password.is_empty())
        .map(gd_install::ArchivePassword::new)
}

/// Error of an installation that gave no executable, with the first files obtained.
fn no_executable(target: &Path) -> ProbeError {
    let files = gd_install::fsops::list_tree(target, &[]);
    ProbeError {
        code: NO_EXECUTABLE.to_owned(),
        message: format!(
            "no executable was found after the installation ({} files)",
            files.len()
        ),
        path: None,
        detail: None,
        files: files
            .into_iter()
            .take(MAX_LISTED_FILES)
            .map(|(path, size)| ProbeFile {
                path: path
                    .strip_prefix(target)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                size,
            })
            .collect(),
    }
}

/// Programs of `folder` running in the box (other than the probe).
fn running_in(folder: &Path, own_box: &OwnBox) -> Vec<u32> {
    use gd_common::win::{path_in_folder, process_image, processes};

    let own = std::process::id();
    let folder = folder.display().to_string();
    processes()
        .into_iter()
        .map(|(pid, _)| pid)
        .filter(|pid| *pid != own)
        .filter(|pid| process_image(*pid).is_some_and(|image| path_in_folder(&image, &folder)))
        .filter(|pid| own_box.holds(*pid))
        .collect()
}

/// Stops the programs of the game folder. Returns whether some were running.
fn stop_programs_in(folder: &Path, own_box: &OwnBox) -> bool {
    let running = running_in(folder, own_box);
    for pid in &running {
        gd_common::win::terminate_process(*pid);
    }
    !running.is_empty()
}

/// Whether a program of the game folder runs, checked until `wait` elapses.
fn game_started_within(folder: &Path, wait: Duration, own_box: &OwnBox) -> bool {
    let started = Instant::now();
    loop {
        if !running_in(folder, own_box).is_empty() {
            return true;
        }
        if started.elapsed() >= wait {
            return false;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The end of the execution phase asked by the application, if any.
fn finish_reason(path: &Path) -> Option<RunEndReason> {
    RunEndReason::parse(&std::fs::read_to_string(path).ok()?)
}

#[cfg(windows)]
mod game {
    use std::path::Path;
    use std::process::Child;

    use anyhow::{Context, Result};
    use gd_common::win::OwnedHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };
    use windows::core::PCWSTR;

    /// The started game and the job holding its process tree.
    pub struct Launched {
        child: Child,
        job: Option<OwnedHandle>,
    }

    impl Launched {
        pub fn pid(&self) -> u32 {
            self.child.id()
        }
    }

    /// Starts the game in a job, so that its whole process tree can be stopped.
    pub fn launch(executable: &Path, arguments: Option<&str>) -> Result<Launched> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;

        // Inherited by the game: when one of its libraries is missing, it ends at once with
        // its error code, instead of waiting behind a message of Windows that nobody sees.
        // SAFETY: only changes how the errors of this process are shown.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
        let directory = executable.parent().unwrap_or(executable);
        let child = std::process::Command::new(executable)
            .raw_arg(arguments.unwrap_or_default())
            .current_dir(directory)
            .env("__COMPAT_LAYER", "RunAsInvoker")
            .spawn()
            .with_context(|| format!("cannot start {}", executable.display()))?;
        // SAFETY: unnamed job without security attributes.
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
            .ok()
            .map(OwnedHandle);
        if let Some(job) = &job {
            // SAFETY: valid job and process handles.
            let _ = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) };
        }
        Ok(Launched { child, job })
    }

    /// Stops the launched game and its process tree. Returns whether it was running.
    pub fn stop(launched: Option<Launched>) -> bool {
        let Some(mut launched) = launched else {
            return false;
        };
        let running = matches!(launched.child.try_wait(), Ok(None));
        if let Some(job) = &launched.job {
            // SAFETY: valid job handle.
            let _ = unsafe { TerminateJobObject(job.0, 1) };
        }
        let _ = launched.child.kill();
        running
    }
}

#[cfg(not(windows))]
mod game {
    use std::path::Path;

    use anyhow::{Result, bail};

    pub enum Launched {}

    impl Launched {
        pub fn pid(&self) -> u32 {
            match *self {}
        }
    }

    pub fn launch(_executable: &Path, _arguments: Option<&str>) -> Result<Launched> {
        bail!("games can only be started on Windows")
    }

    pub fn stop(_launched: Option<Launched>) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------------------
// monitor (elevated, outside of the box)
// ---------------------------------------------------------------------------------------

#[cfg(windows)]
mod monitor {
    use std::path::Path;
    use std::time::Duration;

    use anyhow::Result;
    use gd_common::win::quiet_command;
    use gd_monitor::collector::{Collector, sandboxie_api};
    use gd_sandbox::NetworkMode;
    use serde_json::json;

    use super::{Options, write_json};

    const SERVICE_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\SbieSvc";

    fn reg(args: &[&str]) -> Option<String> {
        let output = quiet_command("reg.exe").args(args).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Current `LogFile` value of the Sandboxie service, if any.
    fn current_log_setting() -> Option<String> {
        let output = reg(&["query", SERVICE_KEY, "/v", "LogFile"])?;
        output.lines().find_map(|line| {
            let line = line.trim();
            line.strip_prefix("LogFile")
                .and_then(|rest| rest.trim().strip_prefix("REG_SZ"))
                .map(|value| value.trim().to_owned())
        })
    }

    pub fn run(options: &Options) -> Result<()> {
        let box_name = options.get("box")?.to_owned();
        let output_path = options.path("output")?;
        let ready_path = options.path("ready")?;
        let stop_path = options.path("stop")?;
        let max = Duration::from_secs(options.seconds("max-secs", 3600));

        // Sandboxie messages of the test, written by the service (read for each message).
        let previous_log = current_log_setting();
        let log_set = match options.get("log") {
            Ok(log) => reg(&[
                "add",
                SERVICE_KEY,
                "/v",
                "LogFile",
                "/t",
                "REG_SZ",
                "/d",
                &format!("2;{log}"),
                "/f",
            ])
            .is_some(),
            Err(_) => false,
        };

        let connections = options.get("network").ok() == Some(NetworkMode::Filter.as_str());
        let collector = Collector::start(&box_name, connections);
        let api = options
            .get("sandboxie")
            .ok()
            .and_then(|root| sandboxie_api(Path::new(root)));
        let version = api.as_ref().and_then(|api| api.version());
        write_json(
            &ready_path,
            &json!({ "etw": collector.is_running(), "errors": collector.errors(), "messages": log_set }),
        )?;
        collector.watch(api.as_ref(), &|| stop_path.exists(), max);
        let output = collector.finish(version);

        if log_set {
            match previous_log {
                Some(value) => {
                    reg(&[
                        "add",
                        SERVICE_KEY,
                        "/v",
                        "LogFile",
                        "/t",
                        "REG_SZ",
                        "/d",
                        &value,
                        "/f",
                    ]);
                }
                None => {
                    reg(&["delete", SERVICE_KEY, "/v", "LogFile", "/f"]);
                }
            }
        }
        write_json(&output_path, &output)
    }
}

#[cfg(not(windows))]
mod monitor {
    use anyhow::{Result, bail};

    use super::Options;

    pub fn run(_options: &Options) -> Result<()> {
        bail!("the monitor only runs on Windows")
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let result = match command.as_str() {
        "--version" | "-V" => {
            println!("gd-probe {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "install" => Options::parse(args).and_then(|options| install(&options)),
        "monitor" => Options::parse(args).and_then(|options| monitor::run(&options)),
        "filter" => Options::parse(args).and_then(|options| filter::run(&options)),
        "restore-filter" => Options::parse(args).and_then(|options| filter::restore(&options)),
        _ => Err(anyhow::anyhow!(
            "usage: gd-probe <install|monitor|filter|restore-filter> [--option value]…"
        )),
    };
    if let Err(error) = result {
        eprintln!("gd-probe: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_options() {
        let options = Options::parse(
            [
                "--source",
                "a",
                "--exclude",
                "x",
                "--exclude",
                "y",
                "--run-secs",
                "60",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert_eq!(options.get("source").unwrap(), "a");
        assert_eq!(options.all("exclude"), vec!["x", "y"]);
        assert_eq!(options.seconds("run-secs", 180), 60);
        assert_eq!(options.seconds("install-timeout", 900), 900);
        assert!(options.get("target").is_err());
        assert!(Options::parse(["oops"].into_iter().map(String::from)).is_err());
        assert!(Options::parse(["--source"].into_iter().map(String::from)).is_err());
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gd-probe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_password_file_is_read_once() {
        let dir = temp_dir("password");
        let file = dir.join("password");
        std::fs::write(&file, "s3cret\r\n").unwrap();
        let options = Options::parse(
            ["--password-file", file.to_str().unwrap()]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(read_password(&options).unwrap().expose(), "s3cret");
        assert!(!file.exists());
        assert!(read_password(&options).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_installation_without_executable_lists_its_files() {
        let dir = temp_dir("no-exe");
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data").join("level.pak"), [0u8; 12]).unwrap();
        std::fs::write(dir.join("readme.txt"), b"hi").unwrap();
        let error = no_executable(&dir);
        assert_eq!(error.code, NO_EXECUTABLE);
        let mut files: Vec<(String, u64)> = error
            .files
            .iter()
            .map(|file| (file.path.replace('\\', "/"), file.size))
            .collect();
        files.sort();
        assert_eq!(
            files,
            vec![
                ("data/level.pak".to_owned(), 12),
                ("readme.txt".to_owned(), 2)
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_application_ends_the_execution_phase() {
        let dir = temp_dir("finish");
        let finish = dir.join(FINISH_FILE);
        let run = |duration| {
            watch::run_phase(
                &dir,
                &OwnBox::unknown(),
                None,
                &finish,
                duration,
                &dir.join("captures"),
                &mut |_| {},
            )
            .0
        };
        assert_eq!(run(Duration::ZERO), RunEndReason::DurationElapsed);
        std::fs::write(&finish, "all_processes_exited").unwrap();
        let started = Instant::now();
        assert_eq!(
            run(Duration::from_secs(60)),
            RunEndReason::AllProcessesExited
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        std::fs::write(&finish, "finish_requested").unwrap();
        assert_eq!(finish_reason(&finish), Some(RunEndReason::FinishRequested));
        // A partly written signal is read again later.
        std::fs::write(&finish, "").unwrap();
        assert_eq!(finish_reason(&finish), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_game_folder_runs_nothing() {
        let dir = temp_dir("empty");
        assert!(!game_started_within(
            &dir,
            Duration::ZERO,
            &OwnBox::unknown()
        ));
        assert!(!stop_programs_in(&dir, &OwnBox::unknown()));
        assert!(!game::stop(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Program used as a "game" started by an installer (see below).
    #[test]
    fn sleeps_when_asked() {
        if std::env::var_os("GD_PROBE_TEST_SLEEP").is_some() {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_game_started_by_the_installer_is_observed_then_stopped() {
        let dir = temp_dir("installer-game");
        let game = dir.join("game.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &game).unwrap();
        let mut child = std::process::Command::new(&game)
            .args(["tests::sleeps_when_asked", "--exact"])
            .env("GD_PROBE_TEST_SLEEP", "1")
            .spawn()
            .unwrap();
        assert!(game_started_within(
            &dir,
            Duration::from_secs(10),
            &OwnBox::unknown()
        ));
        assert!(stop_programs_in(&dir, &OwnBox::unknown()));
        let status = child.wait().unwrap();
        assert!(!status.success());
        assert!(!game_started_within(
            &dir,
            Duration::ZERO,
            &OwnBox::unknown()
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
