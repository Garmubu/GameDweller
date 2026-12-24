//! Installation of downloads: checks, background jobs, progress events and results.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gd_common::sync::lock;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download};
use gd_core::games::{self, GameStatus};
use gd_core::installations::{self, NewInstallation, VersionSource};
use gd_core::releases;
use gd_core::security_reports::{self, KIND_SANDBOX, KIND_STATIC, VERDICT_RUNNING};
use gd_core::settings::AfterInstall;
use gd_core::version::GameVersion;
use gd_install::{InstallError, InstallMode, InstallRequest, InstallerKind, Observer, Progress};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Maximum duration of a silent installer started from the application.
const INSTALLER_TIMEOUT: Duration = Duration::from_secs(4 * 3600);

/// Name of the temporary folder created in the library for extractions.
pub(crate) const WORK_FOLDER: &str = ".gamedweller-work";

/// An installation in progress.
pub struct InstallJob {
    game_id: i64,
    download_id: i64,
    cancel: AtomicBool,
    progress: Mutex<Option<Progress>>,
}

/// State of an installation, sent to the interface.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallStatus {
    pub game_id: i64,
    pub download_id: i64,
    pub progress: Option<Progress>,
}

/// End of an installation, sent to the interface.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallFinished {
    pub game_id: i64,
    pub title: String,
    pub ok: bool,
    pub cancelled: bool,
    pub code: Option<String>,
    pub message: Option<String>,
    /// No executable could be chosen automatically.
    pub needs_executable: bool,
}

/// Installations in progress, by game.
#[derive(Default)]
pub struct InstallJobs {
    jobs: Mutex<HashMap<i64, Arc<InstallJob>>>,
}

impl InstallJobs {
    fn begin(&self, game_id: i64, download_id: i64) -> Option<Arc<InstallJob>> {
        let mut jobs = lock(&self.jobs);
        if jobs.contains_key(&game_id) {
            return None;
        }
        let job = Arc::new(InstallJob {
            game_id,
            download_id,
            cancel: AtomicBool::new(false),
            progress: Mutex::new(None),
        });
        jobs.insert(game_id, job.clone());
        Some(job)
    }

    fn end(&self, game_id: i64) {
        lock(&self.jobs).remove(&game_id);
    }

    /// An installation of the game is in progress.
    pub fn contains(&self, game_id: i64) -> bool {
        lock(&self.jobs).contains_key(&game_id)
    }

    /// Requests the cancellation of the installation of a game.
    pub fn cancel(&self, game_id: i64) -> bool {
        match lock(&self.jobs).get(&game_id) {
            Some(job) => {
                job.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn snapshot(&self) -> Vec<InstallStatus> {
        lock(&self.jobs).values().map(|job| job.status()).collect()
    }
}

impl InstallJob {
    fn status(&self) -> InstallStatus {
        InstallStatus {
            game_id: self.game_id,
            download_id: self.download_id,
            progress: lock(&self.progress).clone(),
        }
    }
}

/// Forwards installation progress to the interface.
struct JobObserver {
    app: AppHandle,
    job: Arc<InstallJob>,
}

impl Observer for JobObserver {
    fn progress(&self, progress: Progress) {
        *lock(&self.job.progress) = Some(progress);
        let _ = self.app.emit(events::INSTALL_PROGRESS, self.job.status());
    }

    fn cancelled(&self) -> bool {
        self.job.cancel.load(Ordering::Relaxed)
    }
}

/// Security state of a download, deciding whether it may be installed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCheck {
    pub static_verdict: Option<String>,
    pub sandbox_verdict: Option<String>,
    /// An analysis or a test of the download is running.
    pub analysis_running: bool,
    /// The download has not been tested and installing without test is not allowed.
    pub test_required: bool,
    /// A verdict reports malicious behaviour: an explicit confirmation is required.
    pub risky: bool,
    /// The download is a password-protected archive whose password was not given yet.
    pub password_required: bool,
}

/// What an installation would do.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPreviewView {
    pub download_id: i64,
    pub kind: Option<InstallerKind>,
    pub entry: Option<String>,
    pub silent: bool,
    pub requires_administrator: Option<bool>,
    pub target: String,
    pub target_not_empty: bool,
    pub check: InstallCheck,
}

/// Evaluates the security reports of a download.
pub async fn check(state: &AppState, download_id: i64) -> CommandResult<InstallCheck> {
    let download = downloads::get(&state.db, download_id).await?;
    let password_required = crate::protection::needs_password(state, &download);
    let static_report =
        security_reports::latest_for_download(&state.db, download_id, KIND_STATIC).await?;
    let sandbox_report =
        security_reports::latest_for_download(&state.db, download_id, KIND_SANDBOX).await?;
    let analysis_running = [&static_report, &sandbox_report].iter().any(|report| {
        report
            .as_ref()
            .is_some_and(|r| r.verdict == VERDICT_RUNNING)
    });
    let tested = sandbox_report
        .as_ref()
        .is_some_and(|report| security_reports::is_complete_test(&report.verdict));
    let allow_untested = state.settings.read().await.allow_install_without_test;
    let risky = [&static_report, &sandbox_report]
        .iter()
        .any(|report| report.as_ref().is_some_and(|r| r.verdict == "malicious"));
    Ok(InstallCheck {
        static_verdict: static_report.map(|report| report.verdict),
        sandbox_verdict: sandbox_report.map(|report| report.verdict),
        analysis_running,
        test_required: !tested && !allow_untested,
        risky,
        password_required,
    })
}

/// Downloaded content and the absolute paths of the excluded files.
pub fn download_paths(download: &Download) -> CommandResult<(PathBuf, Vec<PathBuf>)> {
    let content = download
        .content_path
        .clone()
        .or_else(|| download.save_path.clone())
        .map(PathBuf::from)
        .ok_or_else(|| {
            CommandError::new(
                "install.no_files",
                "The location of the downloaded files is unknown.",
            )
        })?;
    if !content.exists() {
        return Err(CommandError::new(
            "install.missing_files",
            format!("The downloaded files are missing: {}", content.display()),
        ));
    }
    let base = download
        .save_path
        .clone()
        .map(PathBuf::from)
        .or_else(|| content.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| content.clone());
    let excluded = download
        .excluded_files
        .iter()
        .map(|relative| base.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR)))
        .collect();
    Ok((content, excluded))
}

/// Refuses an installation that would not leave the free space asked in Settings › Games
/// (the extraction itself checks that the files fit).
async fn check_free_space(
    state: &AppState,
    library: &Path,
    download_size: Option<i64>,
) -> CommandResult<()> {
    let reserve_mb = state.settings.read().await.min_free_space_mb;
    let existing = library.ancestors().find(|folder| folder.is_dir());
    let Some(available) = existing.and_then(gd_install::platform::free_space) else {
        return Ok(());
    };
    let needed = u64::try_from(download_size.unwrap_or(0).max(0)).unwrap_or(0);
    let reserve = reserve_mb.saturating_mul(1024 * 1024);
    if available < needed.saturating_add(reserve) {
        let mb = |bytes: u64| bytes / (1024 * 1024);
        return Err(CommandError::new(
            "install.no_space",
            format!(
                "Not enough free space: {} MB available, {} MB needed and {} MB to keep free.",
                mb(available),
                mb(needed),
                reserve_mb
            ),
        )
        .with_detail(Some(format!(
            "{} / {} + {}",
            mb(available),
            mb(needed),
            reserve_mb
        ))));
    }
    Ok(())
}

/// Removes the torrent from the client once its game is installed, as chosen in
/// Settings › Games.
async fn after_install(state: &AppState, download: &Download) {
    let choice = state.settings.read().await.after_install;
    let delete_files = match choice {
        AfterInstall::Keep => return,
        AfterInstall::RemoveTorrent => false,
        AfterInstall::RemoveTorrentAndFiles => true,
    };
    let Some(hash) = download.client_hash.as_deref() else {
        return;
    };
    // the torrents sharing these files leave first
    crate::crossseed::remove_for_download(state, download.id).await;
    match state.client_of(download).await {
        Ok((_, client)) => {
            if let Err(error) = client.remove(hash, delete_files).await {
                tracing::warn!(%error, "cannot remove the torrent after the installation");
            }
        }
        Err(error) => tracing::warn!(code = %error.code, "no torrent client to remove the torrent"),
    }
}

async fn target_folder(state: &AppState, title: &str) -> CommandResult<PathBuf> {
    Ok(state
        .library_dir()
        .await?
        .join(gd_install::fsops::folder_name(title)))
}

pub async fn preview(state: &AppState, download_id: i64) -> CommandResult<InstallPreviewView> {
    let download = downloads::get(&state.db, download_id).await?;
    let check = check(state, download_id).await?;
    let (content, excluded) = download_paths(&download)?;
    let target = target_folder(state, &download.game_title).await?;
    let target_for_check = target.clone();
    let (detected, target_not_empty) = tauri::async_runtime::spawn_blocking(move || {
        (
            gd_install::preview(&content, &excluded),
            !gd_install::fsops::is_empty_dir(&target_for_check),
        )
    })
    .await
    .map_err(|e| CommandError::internal(e.to_string()))?;
    Ok(InstallPreviewView {
        download_id,
        kind: detected.as_ref().map(|preview| preview.kind),
        entry: detected
            .as_ref()
            .map(|preview| preview.entry.display().to_string()),
        silent: detected.as_ref().is_some_and(|preview| preview.silent),
        requires_administrator: detected.and_then(|preview| preview.requires_administrator),
        target: target.display().to_string(),
        target_not_empty,
        check,
    })
}

/// Starts the installation of a download in the background.
pub async fn start(
    app: &AppHandle,
    download_id: i64,
    mode: InstallMode,
    confirm_risk: bool,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let download = downloads::get(&state.db, download_id).await?;
    if download.state != downloads::state::COMPLETED {
        return Err(CommandError::new(
            "install.not_completed",
            "The download is not complete.",
        ));
    }
    let check = check(&state, download_id).await?;
    if check.analysis_running {
        return Err(CommandError::new(
            "install.analysis_running",
            "An analysis of this download is still running.",
        ));
    }
    if check.test_required {
        return Err(CommandError::new(
            "install.test_required",
            "Test this download in the sandbox before installing it.",
        ));
    }
    if check.risky && !confirm_risk {
        return Err(CommandError::new(
            "install.confirm_required",
            "Malicious behaviour was reported: confirm the installation.",
        ));
    }
    if check.password_required {
        return Err(CommandError::new(
            "install_password",
            "The archive is protected by a password.",
        ));
    }
    let password =
        crate::protection::password(&state, download.id).map(gd_install::ArchivePassword::new);
    let (content, excluded) = download_paths(&download)?;
    let library = state.library_dir().await?;
    check_free_space(&state, &library, download.total_size).await?;
    let target = library.join(gd_install::fsops::folder_name(&download.game_title));
    let work_dir = library.join(WORK_FOLDER).join(download_id.to_string());
    let job = state
        .installs
        .begin(download.game_id, download_id)
        .ok_or_else(|| {
            CommandError::new(
                "install.already_running",
                "This game is already being installed.",
            )
        })?;
    let _ = app.emit(events::INSTALL_PROGRESS, job.status());

    let request = InstallRequest {
        source: content,
        target,
        work_dir,
        title: download.game_title.clone(),
        mode,
        interactive_fallback: true,
        allow_elevation: true,
        run_as_invoker: false,
        installer_timeout: Some(INSTALLER_TIMEOUT),
        excluded,
        mount_images: true,
        password,
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        run(&handle, job, download, request).await;
    });
    Ok(())
}

async fn run(app: &AppHandle, job: Arc<InstallJob>, download: Download, request: InstallRequest) {
    let state = app.state::<AppState>();
    // One installation at a time; the others wait here.
    let _guard = state.install_lock.lock().await;
    let game_id = download.game_id;
    tracing::info!(game_id, download_id = download.id, target = %request.target.display(), "installation started");
    let observer = JobObserver {
        app: app.clone(),
        job: job.clone(),
    };
    let blocking_request = request.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        gd_install::install(&blocking_request, &observer)
    })
    .await
    .unwrap_or_else(|error| Err(InstallError::Launch(error.to_string())));
    remove_empty(request.work_dir.parent());

    let finished = match result {
        Ok(outcome) => {
            let best = if outcome.executables.ambiguous {
                None
            } else {
                outcome.executables.best().map(|exe| exe.relative.clone())
            };
            let (version, source) =
                installed_version(&state, download.release_id, &request.target).await;
            let saved = installations::save(
                &state.db,
                &NewInstallation {
                    game_id,
                    download_id: Some(download.id),
                    path: request.target.display().to_string(),
                    executable: best.clone(),
                    installer_kind: Some(outcome.kinds_label()),
                    title: download.release_title.clone(),
                    version,
                    version_source: Some(source),
                    found_by_scan: false,
                },
            )
            .await;
            match saved {
                Ok(_) => {
                    let _ =
                        games::set_status(&state.db, game_id, GameStatus::Installed, None).await;
                    after_install(&state, &download).await;
                    crate::crossseed::after_install(app, download.id).await;
                    activity::record_quietly(
                        &state.db,
                        NewActivity::new(
                            ActivityKind::Installation,
                            format!("{} installed", download.game_title),
                        )
                        .game(game_id)
                        .level(ActivityLevel::Success)
                        .data(json!({
                            "title": download.game_title,
                            "release": download.release_title,
                            "path": request.target.display().to_string(),
                            "steps": outcome.kinds_label(),
                            "interactive": outcome.interactive,
                            "elevated": outcome.elevated,
                            "executable": best,
                            "skipped": outcome.skipped,
                            "dropped": outcome
                                .dropped
                                .iter()
                                .filter(|path| gd_install::fsops::is_link_file(Path::new(path)))
                                .collect::<Vec<_>>(),
                        })),
                    )
                    .await;
                    InstallFinished {
                        game_id,
                        title: download.game_title.clone(),
                        ok: true,
                        cancelled: false,
                        code: None,
                        message: None,
                        needs_executable: best.is_none(),
                    }
                }
                Err(error) => failure(&state, &download, error.code(), &error.to_string()).await,
            }
        }
        Err(InstallError::Cancelled) => {
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::Installation,
                    format!("Installation of {} cancelled", download.game_title),
                )
                .game(game_id)
                .level(ActivityLevel::Warning)
                .data(json!({ "title": download.game_title, "cancelled": true })),
            )
            .await;
            InstallFinished {
                game_id,
                title: download.game_title.clone(),
                ok: false,
                cancelled: true,
                code: Some(InstallError::Cancelled.code().to_owned()),
                message: None,
                needs_executable: false,
            }
        }
        Err(error) => failure(&state, &download, error.code(), &error.to_string()).await,
    };
    state.installs.end(game_id);
    let _ = app.emit(events::INSTALL_FINISHED, &finished);
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
}

async fn failure(
    state: &AppState,
    download: &Download,
    code: &str,
    message: &str,
) -> InstallFinished {
    tracing::warn!(
        game_id = download.game_id,
        code,
        message,
        "installation failed"
    );
    let _ = games::set_transfer_status(
        &state.db,
        download.game_id,
        GameStatus::Error,
        Some(message),
    )
    .await;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Installation,
            format!("Installation of {} failed: {message}", download.game_title),
        )
        .game(download.game_id)
        .level(ActivityLevel::Error)
        .data(json!({ "title": download.game_title, "code": code, "error": message })),
    )
    .await;
    InstallFinished {
        game_id: download.game_id,
        title: download.game_title.clone(),
        ok: false,
        cancelled: false,
        code: Some(code.to_owned()),
        message: Some(message.to_owned()),
        needs_executable: false,
    }
}

/// Version of a release just installed: the one of its name, or the one its GOG installer
/// wrote.
async fn installed_version(
    state: &AppState,
    release_id: i64,
    target: &Path,
) -> (GameVersion, VersionSource) {
    let named = releases::get(&state.db, release_id)
        .await
        .map(|release| release.game_version())
        .unwrap_or_default();
    if named.is_known() {
        return (named, VersionSource::Release);
    }
    let folder = target.to_path_buf();
    let version =
        tauri::async_runtime::spawn_blocking(move || gd_install::gog::installed_version(&folder))
            .await
            .unwrap_or_default();
    (GameVersion::new(version, None), VersionSource::Gog)
}

fn remove_empty(folder: Option<&Path>) {
    if let Some(folder) = folder
        && gd_install::fsops::is_empty_dir(folder)
    {
        let _ = std::fs::remove_dir(folder);
    }
}

/// The installation of a game, or the error `install.not_installed`.
pub(crate) async fn installation_of(
    state: &AppState,
    game_id: i64,
) -> CommandResult<installations::Installation> {
    installations::get_for_game(&state.db, game_id)
        .await?
        .ok_or_else(|| CommandError::new("install.not_installed", "This game is not installed."))
}
