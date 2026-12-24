//! Isolated tests in Sandboxie: queue (one test at a time), orchestration of the box, of
//! the elevated collector and of the probe, analysis and report.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use gd_common::sync::lock;
use gd_common::text::decode_log;
use gd_common::win::{process_image, quiet_command};
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download};
use gd_core::games::{self, GameStatus};
use gd_core::installations;
use gd_core::security_reports::{self, KIND_SANDBOX, VERDICT_RUNNING};
use gd_monitor::boxfs::{self, InstalledGame, PathMapping};
use gd_monitor::model::{
    FINISH_FILE, FilterState, MonitorOutput, ProbeResult, RunEndReason, now_ms,
};
use gd_monitor::{AnalysisInput, Phases, SandboxReport};
use gd_sandbox::control::{TERMINATED_AT_START, long_path};
use gd_sandbox::{BoxConfig, NetworkMode, Sandboxie, StartOptions};
use gd_security::verdict::Verdict;
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::elevate::{ElevateError, ElevatedProcess};
use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::installation::Subject;
use crate::state::AppState;

/// Margin added to the planned duration of the probe.
const PROBE_MARGIN: Duration = Duration::from_secs(180);
/// Longest extension of the execution phase by a freeze at startup.
const STARTUP_EXTENSION: Duration =
    Duration::from_millis(gd_monitor::model::MAX_STARTUP_EXTENSION_MS as u64);

/// Time without any program of the game in the box after which the execution phase ends.
const GAME_EXIT_GRACE: Duration = Duration::from_secs(5);

/// Longest wait for the network filter to be turned on or off.
const FILTER_TIMEOUT: Duration = Duration::from_secs(15);

/// Longest idle observation of a test finished early by the user.
const SHORT_IDLE_SECS: u64 = 30;

/// Step of a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestPhase {
    Queued,
    Preparing,
    /// Waiting for the administrator authorisation of the collector.
    Elevation,
    Installing,
    Running,
    Idle,
    Analysing,
    CleaningUp,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestStatus {
    pub report_id: i64,
    pub download_id: i64,
    pub game_id: i64,
    pub title: String,
    pub phase: TestPhase,
    pub phase_started_at: i64,
    /// Planned end of the phase, when known.
    pub phase_ends_at: Option<i64>,
    /// The user asked to finish the test now (the analysis still runs).
    pub finish_requested: bool,
    /// Executable chosen by the user (relative to the installation folder), after a test
    /// that found none.
    #[serde(skip)]
    executable: Option<String>,
    /// How the network of the box is blocked.
    pub network: NetworkMode,
}

/// Queue of the tests.
#[derive(Default)]
pub struct TestQueue {
    statuses: Mutex<Vec<TestStatus>>,
    pending: Mutex<VecDeque<i64>>,
    cancelled: Mutex<HashSet<i64>>,
    wake: tokio::sync::Notify,
}

impl TestQueue {
    pub fn snapshot(&self) -> Vec<TestStatus> {
        lock(&self.statuses).clone()
    }

    fn contains_download(&self, download_id: i64) -> bool {
        lock(&self.statuses)
            .iter()
            .any(|status| status.download_id == download_id)
    }

    fn set_phase(&self, report_id: i64, phase: TestPhase, ends_at: Option<i64>) {
        if let Some(status) = lock(&self.statuses)
            .iter_mut()
            .find(|status| status.report_id == report_id)
        {
            status.phase = phase;
            status.phase_started_at = now_ms();
            status.phase_ends_at = ends_at;
        }
    }

    fn remove(&self, report_id: i64) {
        lock(&self.statuses).retain(|status| status.report_id != report_id);
        lock(&self.cancelled).remove(&report_id);
    }

    fn is_cancelled(&self, report_id: i64) -> bool {
        lock(&self.cancelled).contains(&report_id)
    }

    fn network(&self, report_id: i64) -> NetworkMode {
        lock(&self.statuses)
            .iter()
            .find(|status| status.report_id == report_id)
            .map(|status| status.network)
            .unwrap_or_default()
    }

    fn executable(&self, report_id: i64) -> Option<String> {
        lock(&self.statuses)
            .iter()
            .find(|status| status.report_id == report_id)
            .and_then(|status| status.executable.clone())
    }

    fn is_finish_requested(&self, report_id: i64) -> bool {
        lock(&self.statuses)
            .iter()
            .any(|status| status.report_id == report_id && status.finish_requested)
    }

    /// Asks to end the test now: the game is stopped, a short idle observation follows
    /// and the report is written as usual. Only possible during the installation and the
    /// execution of the game; returns `false` otherwise.
    pub fn finish_now(&self, report_id: i64) -> bool {
        let mut statuses = lock(&self.statuses);
        let Some(status) = statuses.iter_mut().find(|status| {
            status.report_id == report_id
                && matches!(status.phase, TestPhase::Installing | TestPhase::Running)
        }) else {
            return false;
        };
        status.finish_requested = true;
        true
    }

    /// Requests the cancellation of a test. Returns `false` when it is unknown.
    pub fn cancel(&self, report_id: i64) -> bool {
        let known = lock(&self.statuses)
            .iter()
            .any(|status| status.report_id == report_id);
        if known {
            lock(&self.cancelled).insert(report_id);
            self.wake.notify_one();
        }
        known
    }
}

fn emit_statuses(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = app.emit(events::TESTS_CHANGED, state.tests.snapshot());
}

/// The probe: bundled resource, or next to the application in development builds.
pub(crate) fn probe_path(app: &AppHandle) -> Option<PathBuf> {
    crate::sandbox::resource(app, "gd-probe.exe").or_else(|| {
        std::env::current_exe()
            .ok()
            .map(|exe| exe.with_file_name("gd-probe.exe"))
            .filter(|path| path.is_file())
    })
}

/// Queues the test of a completed download, with the executable to run when the user
/// chose one (path relative to the installation folder) and the way to block the network.
/// Returns the report id.
pub async fn queue_test(
    app: &AppHandle,
    download_id: i64,
    executable: Option<String>,
    network: NetworkMode,
) -> CommandResult<i64> {
    if let Some(relative) = &executable
        && gd_install::fsops::safe_join(Path::new("game"), relative).is_err()
    {
        return Err(CommandError::new(
            "test.invalid_executable",
            "The executable must be inside the installation folder.",
        ));
    }
    let state = app.state::<AppState>();
    let download = downloads::get(&state.db, download_id).await?;
    if download.state != downloads::state::COMPLETED {
        return Err(CommandError::new(
            "test.not_completed",
            "The download is not complete.",
        ));
    }
    if state.tests.contains_download(download_id) {
        return Err(CommandError::new(
            "test.already_queued",
            "This download is already being tested.",
        ));
    }
    if crate::protection::needs_password(&state, &download) {
        return Err(CommandError::new(
            "install_password",
            "The archive is protected by a password.",
        ));
    }
    let status = tauri::async_runtime::spawn_blocking(gd_sandbox::detect)
        .await
        .map_err(|e| CommandError::internal(e.to_string()))?;
    if !status.is_ready() {
        return Err(if status.installed {
            CommandError::new(
                "sandbox_service_stopped",
                "The Sandboxie service is not running.",
            )
        } else {
            CommandError::new("sandbox_not_installed", "Sandboxie is not installed.")
        });
    }
    if probe_path(app).is_none() {
        return Err(CommandError::new(
            "test.probe_missing",
            "The test probe is not included in this build.",
        ));
    }
    crate::installation::download_paths(&download)?;
    let report_id =
        security_reports::start(&state.db, download_id, KIND_SANDBOX, Some("sandboxie")).await?;
    lock(&state.tests.statuses).push(TestStatus {
        report_id,
        download_id,
        game_id: download.game_id,
        title: download.game_title.clone(),
        phase: TestPhase::Queued,
        phase_started_at: now_ms(),
        phase_ends_at: None,
        finish_requested: false,
        executable,
        network,
    });
    lock(&state.tests.pending).push_back(report_id);
    state.tests.wake.notify_one();
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::SandboxTest,
            format!("Test of {} queued", download.release_title),
        )
        .game(download.game_id)
        .data(json!({ "title": download.game_title, "release": download.release_title, "reportId": report_id })),
    )
    .await;
    let _ = app.emit(events::SECURITY_CHANGED, download.game_id);
    emit_statuses(app);
    Ok(report_id)
}

/// Runs the queued tests one after the other, for the whole life of the application.
pub fn start_worker(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let next = lock(&app.state::<AppState>().tests.pending).pop_front();
            match next {
                Some(report_id) => run(&app, report_id).await,
                None => {
                    let state = app.state::<AppState>();
                    state.tests.wake.notified().await;
                }
            }
        }
    });
}

/// Paths and settings of one test.
struct TestPlan {
    report_id: i64,
    download: Download,
    box_name: String,
    box_root: PathBuf,
    box_folder: PathBuf,
    test_dir: PathBuf,
    sandboxie: Sandboxie,
    probe: PathBuf,
    source: PathBuf,
    excluded: Vec<PathBuf>,
    /// Folder of the game in the box: the one of the installed game for its update, which
    /// Sandboxie lets the box read and whose changes stay in the box.
    target: PathBuf,
    /// The installed game and its files before the test, for an update.
    installed: Option<InstalledFiles>,
    work: PathBuf,
    /// Probe result, as seen inside the box (`C:\gd-probe-42\result.json`).
    result_in_box: PathBuf,
    /// Same file in the box folder.
    result_on_host: PathBuf,
    install_timeout: u64,
    run_secs: u64,
    idle_secs: u64,
    /// Executable chosen by the user, or the one of the installed game, relative to `target`.
    executable: Option<String>,
    /// Arguments of the installed game.
    arguments: Option<String>,
    network: NetworkMode,
    /// Password of the protected archives, given to the probe through a file of the test
    /// folder that is deleted as soon as the installation starts.
    password: Option<String>,
}

/// The real folder of the game whose update is tested.
struct InstalledFiles {
    /// Size and date of each file.
    before: BTreeMap<String, (u64, Option<SystemTime>)>,
    /// Largest file that the box may copy, in kilobytes.
    copy_limit_kb: u64,
}

/// Room left on the disk of the boxes when a file of the game is copied there.
const FREE_SPACE_KEPT: u64 = 1024 * 1024 * 1024;

/// Reads the folder of the installed game, before its update is tested.
fn installed_files(folder: &Path, box_root: &Path) -> InstalledFiles {
    let before = gd_install::fsops::fingerprint(folder);
    let largest = before.values().map(|(size, _)| *size).max().unwrap_or(0);
    let room = gd_install::platform::free_space(box_root)
        .map_or(u64::MAX, |free| free.saturating_sub(FREE_SPACE_KEPT));
    InstalledFiles {
        before,
        // strictly above the size of the file
        copy_limit_kb: largest.min(room) / 1024 + 1,
    }
}

/// A folder of the games folder that does not exist: in the box, a complete game must not be
/// mixed with the files already there.
fn free_target(library: &Path, title: &str) -> PathBuf {
    let name = gd_install::fsops::folder_name(title);
    let folder = library.join(&name);
    if !folder.exists() {
        return folder;
    }
    (2..)
        .map(|number| library.join(format!("{name} ({number})")))
        .find(|folder| !folder.exists())
        .unwrap_or(folder)
}

impl TestPlan {
    fn password_file(&self) -> PathBuf {
        self.test_dir.join("password")
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive")
        .ok()
        .filter(|drive| drive.len() == 2 && drive.ends_with(':'))
        .unwrap_or_else(|| "C:".to_owned())
}

async fn prepare(app: &AppHandle, report_id: i64) -> CommandResult<TestPlan> {
    let state = app.state::<AppState>();
    let report = security_reports::get(&state.db, report_id).await?;
    let subject = Subject::read(&state, report.download_id).await?;
    let over_game = subject.over_game(None);
    let Subject {
        download,
        installed,
        ..
    } = subject;
    let (content, excluded) = crate::installation::download_paths(&download)?;
    let status = tauri::async_runtime::spawn_blocking(gd_sandbox::detect)
        .await
        .map_err(|e| CommandError::internal(e.to_string()))?;
    let root = status
        .root
        .filter(|_| status.installed)
        .ok_or_else(|| CommandError::new("sandbox_not_installed", "Sandboxie is not installed."))?;
    let probe = probe_path(app)
        .ok_or_else(|| CommandError::new("test.probe_missing", "The test probe is missing."))?;
    let settings = state.settings.read().await.clone();
    let library = state.library_dir().await?;
    let box_name = gd_sandbox::box_name(report_id);
    let box_root = crate::sandbox::box_root(&state);
    let test_dir = state.data_dir.join("tests").join(report_id.to_string());
    std::fs::create_dir_all(&test_dir).map_err(|e| CommandError::new("test.io", e.to_string()))?;
    std::fs::create_dir_all(&box_root).map_err(|e| CommandError::new("test.io", e.to_string()))?;
    let drive = system_drive();
    let installed = installed.filter(|_| over_game);
    let library = long_path(&library);
    let target = match &installed {
        Some(installation) => long_path(Path::new(&installation.path)),
        None => free_target(&library, &download.game_title),
    };
    let executable = state.tests.executable(report_id).or_else(|| {
        // An absolute path is outside of the game.
        installed
            .as_ref()
            .and_then(|installation| installation.executable.clone())
            .filter(|path| Path::new(path).is_relative())
    });
    let arguments = installed
        .as_ref()
        .and_then(|installation| installation.arguments.clone());
    let installed = if installed.is_some() {
        let (folder, box_root) = (target.clone(), box_root.clone());
        let read = move || installed_files(&folder, &box_root);
        Some(
            tauri::async_runtime::spawn_blocking(read)
                .await
                .map_err(|e| CommandError::internal(e.to_string()))?,
        )
    } else {
        None
    };
    let result_in_box = PathBuf::from(format!("{drive}\\gd-probe-{report_id}\\result.json"));
    let box_folder = long_path(&box_root).join(&box_name);
    let result_on_host = box_folder
        .join("drive")
        .join(drive.trim_end_matches(':'))
        .join(format!("gd-probe-{report_id}"))
        .join("result.json");
    Ok(TestPlan {
        report_id,
        box_folder,
        box_root,
        box_name,
        test_dir,
        sandboxie: Sandboxie::new(root),
        probe,
        source: long_path(&content),
        excluded: excluded.iter().map(|path| long_path(path)).collect(),
        target,
        installed,
        work: library
            .join(crate::installation::WORK_FOLDER)
            .join(format!("test-{report_id}")),
        result_in_box,
        result_on_host,
        install_timeout: settings.sandbox_install_timeout_secs,
        run_secs: settings.sandbox_run_secs,
        idle_secs: settings.sandbox_idle_secs,
        executable,
        arguments,
        network: state.tests.network(report_id),
        password: crate::protection::password(&state, download.id),
        download,
    })
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Sleeps until `deadline`, returning early (`false`) when the test is cancelled.
async fn wait_until(app: &AppHandle, report_id: i64, deadline: Instant) -> bool {
    while Instant::now() < deadline {
        if app.state::<AppState>().tests.is_cancelled(report_id) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    true
}

fn set_phase(app: &AppHandle, report_id: i64, phase: TestPhase, duration: Option<Duration>) {
    let ends_at = duration
        .map(|duration| now_ms() + i64::try_from(duration.as_millis()).unwrap_or(i64::MAX / 2));
    app.state::<AppState>()
        .tests
        .set_phase(report_id, phase, ends_at);
    emit_statuses(app);
}

/// Whether a program other than the probe and the Sandboxie helpers runs in the box.
/// Unknown programs, or a failed listing, count as running.
fn game_running(sandboxie: &Sandboxie, box_name: &str) -> bool {
    match sandboxie.list_pids(box_name) {
        Ok(pids) => pids.into_iter().any(|pid| {
            !process_image(pid).is_some_and(|image| gd_monitor::report::is_helper(&image))
        }),
        Err(_) => true,
    }
}

/// Duration of the idle observation: none when the game did not run (nothing to observe
/// once it is closed), 30 seconds at most for a test finished early by the user.
fn idle_secs(planned: u64, shortened: bool, probe: Option<&ProbeResult>) -> u64 {
    let game_ran = probe.is_some_and(|result| {
        result.run_started_at.is_some()
            && result.run_error.is_none()
            && result.install_error.is_none()
    });
    match (game_ran, shortened) {
        (false, _) => 0,
        (true, true) => planned.min(SHORT_IDLE_SECS),
        (true, false) => planned,
    }
}

fn seconds_between(start: Option<i64>, end: Option<i64>) -> Option<u64> {
    let (start, end) = (start?, end?);
    u64::try_from((end - start).max(0) / 1000).ok()
}

/// What happened while the box was running.
struct Execution {
    phases: Phases,
    monitor: Option<MonitorOutput>,
    monitor_error: Option<String>,
    probe: Option<ProbeResult>,
    probe_error: Option<String>,
    /// State of the network filter, when the test uses it.
    filter: Option<FilterState>,
    cancelled: bool,
}

/// The program that keeps the network filter on during a test: it puts it back as it was when
/// the test ends, and stops the box if the filter goes off.
struct FilterGuard {
    child: Child,
    state: PathBuf,
    stop: PathBuf,
}

impl FilterGuard {
    async fn start(plan: &TestPlan, max: Duration) -> std::io::Result<Self> {
        let state = plan.test_dir.join("filter.json");
        let stop = plan.test_dir.join("filter-stop");
        let child = quiet_command(&plan.probe)
            .args(["filter", "--box", &plan.box_name, "--sandboxie"])
            .arg(plan.sandboxie.root())
            .arg("--state")
            .arg(&state)
            .arg("--stop")
            .arg(&stop)
            .arg("--previous")
            .arg(crate::sandbox::previous_filter(&plan.box_root))
            .args(["--parent", &std::process::id().to_string()])
            .args(["--max-secs", &max.as_secs().to_string()])
            .spawn()?;
        let guard = Self { child, state, stop };
        let deadline = Instant::now() + FILTER_TIMEOUT;
        while guard.read().is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(guard)
    }

    fn read(&self) -> Option<FilterState> {
        read_json(&self.state)
    }

    /// State of the filter; its end is a loss, whatever the reason.
    fn check(&mut self) -> FilterState {
        let ended = !matches!(self.child.try_wait(), Ok(None));
        match self.read() {
            Some(state) if state.active && ended => FilterState {
                lost: true,
                ..FilterState::default()
            },
            Some(state) => state,
            None => FilterState {
                error: Some("the network filter did not start".to_owned()),
                ..FilterState::default()
            },
        }
    }

    /// Ends the filter, once the box is stopped, and waits until it is put back as it was.
    async fn finish(mut self) {
        let _ = std::fs::write(&self.stop, b"stop");
        let deadline = Instant::now() + FILTER_TIMEOUT;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for FilterGuard {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.stop, b"stop");
    }
}

/// Starts the probe in the box, retrying when Sandboxie terminates it at start.
async fn start_probe(plan: &TestPlan) -> Result<std::process::Child, String> {
    let mut arguments = vec![
        "install".to_owned(),
        "--source".to_owned(),
        plan.source.display().to_string(),
        "--target".to_owned(),
        plan.target.display().to_string(),
        "--work".to_owned(),
        plan.work.display().to_string(),
        "--title".to_owned(),
        plan.download.game_title.clone(),
        "--result".to_owned(),
        plan.result_in_box.display().to_string(),
        "--install-timeout".to_owned(),
        plan.install_timeout.to_string(),
        "--run-secs".to_owned(),
        plan.run_secs.to_string(),
        "--sandboxie".to_owned(),
        plan.sandboxie.root().display().to_string(),
        "--network".to_owned(),
        plan.network.as_str().to_owned(),
    ];
    if plan.installed.is_some() {
        arguments.extend(["--scope".to_owned(), "overlay".to_owned()]);
    }
    for path in &plan.excluded {
        arguments.push("--exclude".to_owned());
        arguments.push(path.display().to_string());
    }
    if let Some(executable) = &plan.executable {
        arguments.push("--executable".to_owned());
        arguments.push(executable.clone());
    }
    if let Some(game_arguments) = &plan.arguments {
        arguments.push("--arguments".to_owned());
        arguments.push(game_arguments.clone());
    }
    if let Some(password) = &plan.password {
        let file = plan.password_file();
        std::fs::write(&file, password).map_err(|error| error.to_string())?;
        arguments.push("--password-file".to_owned());
        arguments.push(file.display().to_string());
    }
    let mut last_error = String::new();
    for _ in 0..3 {
        let mut child = plan
            .sandboxie
            .start_in_box(
                &plan.box_name,
                &plan.probe,
                &arguments,
                StartOptions {
                    wait: true,
                    hide_window: false,
                },
            )
            .map_err(|error| error.to_string())?;
        tokio::time::sleep(Duration::from_secs(3)).await;
        match child.try_wait() {
            Ok(None) => return Ok(child),
            Ok(Some(status)) if status.code() == Some(TERMINATED_AT_START) => {
                last_error = "the probe was terminated by Sandboxie at start".to_owned();
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            Ok(Some(status)) => {
                // The probe may have finished very quickly (nothing to install).
                if plan.result_on_host.is_file() {
                    return Ok(child);
                }
                return Err(format!("the probe exited at once ({:?})", status.code()));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Err(last_error)
}

async fn execute(app: &AppHandle, plan: &TestPlan) -> Result<Execution, String> {
    let report_id = plan.report_id;
    let mut phases = Phases {
        install_timeout_secs: plan.install_timeout,
        run_secs: plan.run_secs,
        idle_secs: plan.idle_secs,
        started_at: now_ms(),
        ..Phases::default()
    };

    // The box.
    set_phase(app, report_id, TestPhase::Preparing, None);
    let config = BoxConfig {
        root: plan.box_root.clone(),
        read_only: vec![plan.source.clone()],
        network: plan.network,
        copy_limit_kb: plan.installed.as_ref().map(|game| game.copy_limit_kb),
    };
    let sandboxie = plan.sandboxie.clone();
    let box_name = plan.box_name.clone();
    tauri::async_runtime::spawn_blocking(move || sandboxie.create_box(&box_name, &config))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

    let total = plan.install_timeout
        + plan.run_secs
        + STARTUP_EXTENSION.as_secs()
        + plan.idle_secs
        + PROBE_MARGIN.as_secs();
    let mut guard = None;
    if plan.network == NetworkMode::Filter {
        let started = FilterGuard::start(plan, Duration::from_secs(total)).await;
        let state = match started {
            Ok(started) => guard.insert(started).check(),
            Err(error) => FilterState {
                error: Some(error.to_string()),
                ..FilterState::default()
            },
        };
        if !state.active {
            // never without a blocked network
            phases.finished_at = now_ms();
            return Ok(Execution {
                phases,
                monitor: None,
                monitor_error: None,
                probe: None,
                probe_error: None,
                filter: Some(state),
                cancelled: false,
            });
        }
    }

    // The elevated collector.
    set_phase(app, report_id, TestPhase::Elevation, None);
    let output_path = plan.test_dir.join("monitor.json");
    let ready_path = plan.test_dir.join("ready.json");
    let stop_path = plan.test_dir.join("stop");
    let log_path = long_path(&plan.test_dir).join("sandboxie.log");
    let monitor_arguments = vec![
        "monitor".to_owned(),
        "--box".to_owned(),
        plan.box_name.clone(),
        "--sandboxie".to_owned(),
        plan.sandboxie.root().display().to_string(),
        "--output".to_owned(),
        output_path.display().to_string(),
        "--ready".to_owned(),
        ready_path.display().to_string(),
        "--stop".to_owned(),
        stop_path.display().to_string(),
        "--log".to_owned(),
        log_path.display().to_string(),
        "--max-secs".to_owned(),
        total.to_string(),
        "--network".to_owned(),
        plan.network.as_str().to_owned(),
    ];
    let probe = plan.probe.clone();
    let monitor = tauri::async_runtime::spawn_blocking(move || {
        ElevatedProcess::spawn(&probe, &monitor_arguments)
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut monitor_error = None;
    let monitor = match monitor {
        Ok(process) => {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !ready_path.is_file() && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            if !ready_path.is_file() {
                monitor_error = Some("the collector did not start".to_owned());
            }
            Some(process)
        }
        Err(ElevateError::Refused) => {
            monitor_error =
                Some("the administrator rights request for the collector was refused".to_owned());
            None
        }
        Err(ElevateError::Failed(message)) => {
            monitor_error = Some(message);
            None
        }
    };

    // The probe: installation, then execution of the game.
    set_phase(
        app,
        report_id,
        TestPhase::Installing,
        Some(Duration::from_secs(plan.install_timeout)),
    );
    let mut probe_error = None;
    let mut cancelled = false;
    let mut interrupted = false;
    let mut filter = guard.is_some().then(FilterState::default);
    match start_probe(plan).await {
        Ok(mut child) => {
            let deadline = Instant::now()
                + Duration::from_secs(plan.install_timeout + plan.run_secs)
                + STARTUP_EXTENSION
                + PROBE_MARGIN;
            let finish_signal = plan.result_on_host.with_file_name(FINISH_FILE);
            let mut running_phase = false;
            let mut password_pending = plan.password.is_some();
            let mut signalled = false;
            let mut quiet_since: Option<Instant> = None;
            let state = app.state::<AppState>();
            loop {
                let tests = &state.tests;
                if tests.is_cancelled(report_id) {
                    cancelled = true;
                    break;
                }
                if let Some(guard) = &mut guard {
                    let state = guard.check();
                    if !state.active {
                        filter = Some(state);
                        break;
                    }
                }
                if Instant::now() > deadline {
                    probe_error = Some("the probe did not finish in time".to_owned());
                    break;
                }
                if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                    break;
                }
                if password_pending
                    && read_json::<ProbeResult>(&plan.result_on_host)
                        .is_some_and(|result| result.install_started_at.is_some())
                {
                    // The probe has read the password: it no longer stays on disk.
                    let _ = std::fs::remove_file(plan.password_file());
                    password_pending = false;
                }
                if !running_phase
                    && let Some(result) = read_json::<ProbeResult>(&plan.result_on_host)
                    && result.run_started_at.is_some()
                {
                    running_phase = true;
                    set_phase(
                        app,
                        report_id,
                        TestPhase::Running,
                        Some(Duration::from_secs(plan.run_secs)),
                    );
                }
                let finish = tests.is_finish_requested(report_id);
                if finish && !running_phase {
                    // The game will not run: the box is closed and analysed as it is.
                    interrupted = true;
                    break;
                }
                if running_phase && !signalled {
                    let reason = if finish {
                        Some(RunEndReason::FinishRequested)
                    } else {
                        let sandboxie = plan.sandboxie.clone();
                        let box_name = plan.box_name.clone();
                        let running = tauri::async_runtime::spawn_blocking(move || {
                            game_running(&sandboxie, &box_name)
                        })
                        .await
                        .unwrap_or(true);
                        if running {
                            quiet_since = None;
                            None
                        } else {
                            let quiet = *quiet_since.get_or_insert_with(Instant::now);
                            (quiet.elapsed() >= GAME_EXIT_GRACE)
                                .then_some(RunEndReason::AllProcessesExited)
                        }
                    };
                    if let Some(reason) = reason {
                        // Read by the probe as `C:\gd-probe-<id>\finish`.
                        match std::fs::write(&finish_signal, reason.as_str()) {
                            Ok(()) => signalled = true,
                            Err(error) => {
                                tracing::warn!(%error, "cannot ask the probe to end the game");
                            }
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
        }
        Err(error) => probe_error = Some(error),
    }
    let probe_result = read_json::<ProbeResult>(&plan.result_on_host);
    if let Some(result) = &probe_result {
        phases.install_started_at = result.install_started_at;
        phases.install_finished_at = result.install_finished_at;
        phases.run_started_at = result.run_started_at;
        phases.run_finished_at = result.run_finished_at;
        phases.run_actual_secs = seconds_between(result.run_started_at, result.run_finished_at);
    } else if probe_error.is_none() {
        probe_error = Some("the probe did not write its result".to_owned());
    }
    let shortened = app.state::<AppState>().tests.is_finish_requested(report_id);
    phases.shortened = shortened;
    phases.install_interrupted = interrupted && phases.install_finished_at.is_none();

    // Idle observation: what keeps running once the game is closed. A test finished early
    // keeps a short one: some programs only act once the game is closed.
    let idle_secs = idle_secs(plan.idle_secs, shortened, probe_result.as_ref());
    let is_blocked = filter.as_ref().is_none_or(|filter| !filter.lost);
    if !cancelled && !interrupted && is_blocked && idle_secs > 0 {
        set_phase(
            app,
            report_id,
            TestPhase::Idle,
            Some(Duration::from_secs(idle_secs)),
        );
        phases.idle_started_at = Some(now_ms());
        cancelled = !wait_until(
            app,
            report_id,
            Instant::now() + Duration::from_secs(idle_secs),
        )
        .await;
        phases.idle_finished_at = Some(now_ms());
        phases.idle_actual_secs = seconds_between(phases.idle_started_at, phases.idle_finished_at);
        if let Some(guard) = &mut guard {
            let state = guard.check();
            if !state.active {
                filter = Some(state);
            }
        }
    }

    // Stop everything.
    set_phase(app, report_id, TestPhase::Analysing, None);
    let sandboxie = plan.sandboxie.clone();
    let box_name = plan.box_name.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || sandboxie.terminate(&box_name)).await;
    if let Some(guard) = guard {
        guard.finish().await;
    }
    let _ = std::fs::write(&stop_path, b"stop");
    let monitor_output = match monitor {
        Some(process) => {
            let finished = tauri::async_runtime::spawn_blocking(move || {
                let finished = process.wait(Duration::from_secs(60));
                if !finished {
                    process.terminate();
                }
                finished
            })
            .await
            .unwrap_or(false);
            if !finished {
                monitor_error
                    .get_or_insert_with(|| "the collector did not stop in time".to_owned());
            }
            let output = read_json::<MonitorOutput>(&output_path);
            if output.is_none() {
                monitor_error
                    .get_or_insert_with(|| "the collector did not write its result".to_owned());
            }
            output
        }
        None => None,
    };
    phases.finished_at = now_ms();
    Ok(Execution {
        phases,
        monitor: monitor_output,
        monitor_error,
        probe: probe_result,
        probe_error,
        filter,
        cancelled,
    })
}

/// Whether the user played a game since `start`: its folder may have changed.
async fn played_since(state: &AppState, game_id: i64, start: i64) -> bool {
    state.running.list().contains(&game_id)
        || installations::get_for_game(&state.db, game_id)
            .await
            .ok()
            .flatten()
            .and_then(|installation| installation.last_played_at)
            .is_some_and(|played| played >= start)
}

async fn analyse(app: &AppHandle, plan: &TestPlan, execution: Execution) -> SandboxReport {
    let state = app.state::<AppState>();
    let played = played_since(&state, plan.download.game_id, execution.phases.started_at).await;
    let messages = std::fs::read(plan.test_dir.join("sandboxie.log"))
        .map(|bytes| {
            boxfs::parse_log(
                &decode_log(&bytes),
                &plan.box_name,
                gd_common::win::local_offset_ms(),
            )
        })
        .unwrap_or_default();
    let mapping = PathMapping {
        user_profile: std::env::var("USERPROFILE").ok(),
        all_users: std::env::var("ALLUSERSPROFILE").ok(),
    };
    let result_folder = plan
        .result_in_box
        .parent()
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    let mut input = AnalysisInput {
        box_name: plan.box_name.clone(),
        box_folder: plan.box_folder.clone(),
        mapping,
        ignored_paths: vec![result_folder, plan.work.display().to_string()],
        sandboxie_version: execution
            .monitor
            .as_ref()
            .and_then(|monitor| monitor.sandboxie_version.clone()),
        monitor: execution.monitor,
        monitor_error: execution.monitor_error,
        probe: execution.probe,
        probe_error: execution.probe_error,
        messages,
        phases: execution.phases,
        game_folders: vec![
            plan.target.display().to_string(),
            plan.source.display().to_string(),
        ],
        game_title: plan.download.game_title.clone(),
        installed_game: plan.installed.as_ref().map(|installed| InstalledGame {
            folder: plan.target.display().to_string(),
            files: installed.before.keys().cloned().collect(),
            changed: false,
        }),
        network: plan.network,
        filter: execution.filter,
        chosen_executable: state.tests.executable(plan.report_id),
        ..AnalysisInput::default()
    };
    // The proof that the box kept everything: the real folder is as it was before.
    if let (Some(installed), Some(game)) = (&plan.installed, &mut input.installed_game)
        && !played
    {
        let folder = plan.target.clone();
        let after =
            tauri::async_runtime::spawn_blocking(move || gd_install::fsops::fingerprint(&folder))
                .await
                .unwrap_or_default();
        game.changed = after != installed.before;
        if game.changed {
            tracing::error!(folder = %plan.target.display(), "the installed game changed during the test");
        }
    }
    let box_folder = plan.box_folder.clone();
    let hive_work = plan.test_dir.join("hive");
    tauri::async_runtime::spawn_blocking(move || {
        // The box hive is unloaded by Sandboxie shortly after its last program exits.
        let mut registry = Err(String::new());
        for _ in 0..10 {
            registry = gd_monitor::hive::read_box_registry_copy(&box_folder, &hive_work);
            if registry.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        match registry {
            Ok(entries) => input.registry = entries,
            Err(error) => input.registry_error = Some(error),
        }
        match gd_monitor::embedded_rules() {
            Ok(rules) => gd_monitor::analyze(&input, &rules),
            Err(error) => {
                input.probe_error = Some(format!("rules: {error}"));
                gd_monitor::analyze(&input, &[])
            }
        }
    })
    .await
    .unwrap_or_else(|error| {
        tracing::error!(%error, "analysis task failed");
        gd_monitor::analyze(&AnalysisInput::default(), &[])
    })
}

async fn cleanup(plan: &TestPlan) {
    let sandboxie = plan.sandboxie.clone();
    let box_name = plan.box_name.clone();
    let box_root = plan.box_root.clone();
    let test_dir = plan.test_dir.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = sandboxie.remove_box(&box_name, &box_root) {
            tracing::warn!(box_name, %error, "could not remove the test box");
        }
        if let Err(error) = std::fs::remove_dir_all(&test_dir) {
            tracing::warn!(%error, "could not remove the test folder");
        }
    })
    .await;
}

async fn finish_error(app: &AppHandle, report_id: i64, game_id: i64, message: &str) {
    let state = app.state::<AppState>();
    let _ = security_reports::finish(
        &state.db,
        report_id,
        Verdict::Error.as_str(),
        &json!([]),
        &json!({ "errors": [message] }),
    )
    .await;
    activity::record_quietly(
        &state.db,
        NewActivity::new(ActivityKind::SandboxTest, format!("Test failed: {message}"))
            .game(game_id)
            .level(ActivityLevel::Error)
            .data(json!({ "reportId": report_id, "error": message })),
    )
    .await;
}

async fn run(app: &AppHandle, report_id: i64) {
    let state = app.state::<AppState>();
    let game_id = lock(&state.tests.statuses)
        .iter()
        .find(|status| status.report_id == report_id)
        .map_or(0, |status| status.game_id);
    if state.tests.is_cancelled(report_id) {
        finish_error(app, report_id, game_id, "the test was cancelled").await;
        state.tests.remove(report_id);
        emit_statuses(app);
        let _ = app.emit(events::SECURITY_CHANGED, game_id);
        return;
    }
    match security_reports::get(&state.db, report_id).await {
        Ok(report) if report.verdict == VERDICT_RUNNING => {}
        _ => {
            state.tests.remove(report_id);
            emit_statuses(app);
            return;
        }
    }
    tracing::info!(report_id, "isolated test started");
    match prepare(app, report_id).await {
        Ok(plan) => {
            let outcome = execute(app, &plan).await;
            match outcome {
                Ok(execution) if execution.cancelled => {
                    cleanup(&plan).await;
                    finish_error(app, report_id, game_id, "the test was cancelled").await;
                }
                Ok(execution) => {
                    let report = analyse(app, &plan, execution).await;
                    set_phase(app, report_id, TestPhase::CleaningUp, None);
                    cleanup(&plan).await;
                    complete(app, &plan, &report).await;
                }
                Err(error) => {
                    cleanup(&plan).await;
                    finish_error(app, report_id, game_id, &error).await;
                }
            }
        }
        Err(error) => finish_error(app, report_id, game_id, &error.message).await,
    }
    state.tests.remove(report_id);
    emit_statuses(app);
    let _ = app.emit(events::SECURITY_CHANGED, game_id);
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
}

async fn complete(app: &AppHandle, plan: &TestPlan, report: &SandboxReport) {
    let state = app.state::<AppState>();
    let detections = serde_json::to_value(&report.detections).unwrap_or_default();
    let full = serde_json::to_value(report).unwrap_or_default();
    if let Err(error) = security_reports::finish(
        &state.db,
        plan.report_id,
        report.verdict.as_str(),
        &detections,
        &full,
    )
    .await
    {
        tracing::error!(%error, "could not store the test report");
    }
    let game_id = plan.download.game_id;
    if security_reports::is_complete_test(report.verdict.as_str()) {
        let _ = games::set_transfer_status(&state.db, game_id, GameStatus::Tested, None).await;
    }
    let level = crate::analysis::activity_level(report.verdict);
    let install_error = report
        .probe
        .as_ref()
        .and_then(|probe| probe.install_error.as_ref());
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::SandboxTest,
            format!(
                "Test of {}: {}",
                plan.download.release_title,
                report.verdict.as_str()
            ),
        )
        .game(game_id)
        .level(level)
        .data(json!({
            "title": plan.download.game_title,
            "release": plan.download.release_title,
            "verdict": report.verdict.as_str(),
            "detections": report.detections.len(),
            "reportId": plan.report_id,
            "shortened": report.phases.shortened,
            "incomplete": report.incomplete,
            "code": install_error.map(|error| error.code.as_str()),
            "path": install_error.and_then(|error| error.path.as_deref()),
            "detail": install_error.and_then(|error| error.detail.as_deref()),
            "runError": report.probe.as_ref().and_then(|probe| probe.run_error.as_deref()),
            "synthesis": report.diagnostic.as_ref().map(|diagnostic| &diagnostic.synthesis),
        })),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_observation_only_after_the_game_ran() {
        let ran = ProbeResult {
            run_started_at: Some(1),
            run_finished_at: Some(2),
            ..ProbeResult::default()
        };
        assert_eq!(idle_secs(120, false, Some(&ran)), 120);
        assert_eq!(idle_secs(120, true, Some(&ran)), SHORT_IDLE_SECS);
        assert_eq!(idle_secs(10, true, Some(&ran)), 10);
        // The game did not run: no idle observation.
        assert_eq!(idle_secs(120, false, Some(&ProbeResult::default())), 0);
        let failed = ProbeResult {
            run_started_at: Some(1),
            run_error: Some("cannot start".to_owned()),
            ..ProbeResult::default()
        };
        assert_eq!(idle_secs(120, false, Some(&failed)), 0);
        assert_eq!(idle_secs(120, false, None), 0);
    }

    #[test]
    fn a_complete_game_is_tested_in_an_empty_folder() {
        let library = std::env::temp_dir().join(format!("gd-target-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&library);
        assert_eq!(free_target(&library, "Hades"), library.join("Hades"));
        std::fs::create_dir_all(library.join("Hades")).unwrap();
        assert_eq!(free_target(&library, "Hades"), library.join("Hades (2)"));
        std::fs::remove_dir_all(&library).unwrap();
    }

    #[test]
    fn the_copy_limit_follows_the_largest_file() {
        let folder = std::env::temp_dir().join(format!("gd-limit-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("small.pak"), [0u8; 10]).unwrap();
        std::fs::write(folder.join("large.pak"), vec![0u8; 5 * 1024]).unwrap();
        let files = installed_files(&folder, &folder);
        assert_eq!(files.copy_limit_kb, 6);
        assert_eq!(files.before.len(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn durations_in_seconds() {
        assert_eq!(seconds_between(Some(1_000), Some(49_500)), Some(48));
        assert_eq!(seconds_between(Some(5_000), Some(1_000)), Some(0));
        assert_eq!(seconds_between(None, Some(1_000)), None);
    }
}
