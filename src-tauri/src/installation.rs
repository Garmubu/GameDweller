//! Installation of downloads: checks, background jobs, progress events and results.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gd_common::sync::lock;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::components::{self, ComponentKind, NewComponent};
use gd_core::downloads::{self, Download};
use gd_core::games::{self, GameStatus};
use gd_core::installations::{self, Installation, NewInstallation, VersionSource};
use gd_core::releases::{self, Release};
use gd_core::security_reports::{self, KIND_SANDBOX, KIND_STATIC, VERDICT_RUNNING};
use gd_core::settings::AfterInstall;
use gd_core::updates;
use gd_core::version::{GameVersion, Relation};
use gd_install::backup::Backup;
use gd_install::uninstall::size_of;
use gd_install::{
    InstallError, InstallMode, InstallOutcome, InstallRequest, InstallScope, InstallerKind,
    Observer, Overlay, Phase, Progress, Replacement,
};
use serde::{Deserialize, Serialize};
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
    /// Download installed; none for the return to a previous version.
    download_id: Option<i64>,
    cancel: AtomicBool,
    progress: Mutex<Option<Progress>>,
}

/// State of an installation, sent to the interface.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallStatus {
    pub game_id: i64,
    pub download_id: Option<i64>,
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
    pub outcome: InstallEnd,
}

/// What the end of an installation leaves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallEnd {
    /// The game is installed, or was not.
    #[default]
    Game,
    /// An update or a DLC was applied over the game.
    Updated,
    /// The game is back as it was before a failed update.
    Restored,
    /// The user went back to the previous version.
    RolledBack,
}

impl InstallFinished {
    fn new(game_id: i64, title: String) -> Self {
        Self {
            game_id,
            title,
            ok: false,
            cancelled: false,
            code: None,
            message: None,
            needs_executable: false,
            outcome: InstallEnd::Game,
        }
    }

    pub fn rolled_back(game_id: i64, title: String, ok: bool) -> Self {
        Self {
            ok,
            outcome: InstallEnd::RolledBack,
            ..Self::new(game_id, title)
        }
    }
}

/// Installations in progress, by game.
#[derive(Default)]
pub struct InstallJobs {
    jobs: Mutex<HashMap<i64, Arc<InstallJob>>>,
}

impl InstallJobs {
    pub(crate) fn begin(&self, game_id: i64, download_id: Option<i64>) -> Option<Arc<InstallJob>> {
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

    pub(crate) fn end(&self, game_id: i64) {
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
pub(crate) struct JobObserver {
    app: AppHandle,
    job: Arc<InstallJob>,
}

impl JobObserver {
    pub(crate) fn new(app: &AppHandle, job: Arc<InstallJob>) -> Self {
        Self {
            app: app.clone(),
            job,
        }
    }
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
    /// What it does to the installed version of the game, when there is one.
    pub installed: Option<InstalledPreview>,
    /// An update or a DLC of a game that is not installed.
    pub needs_game: bool,
    /// Downloaded updates and DLC that can be applied again once the game is installed.
    pub then: Vec<FollowUp>,
}

/// What an installation does to the installed version of the game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPreview {
    /// Applied over the game (update, DLC); otherwise the game is replaced.
    pub over_game: bool,
    /// The name of the release says that it is an update or a DLC.
    pub partial: bool,
    /// Named after a DLC, the release may also hold the game: the user must tell.
    pub undecided: bool,
    /// Applied as a DLC: its version does not have to be newer than the one of the game.
    pub dlc: bool,
    /// Installed version and version of the release, when known.
    pub version: Option<String>,
    pub release_version: Option<String>,
    /// The version of the release compared with the installed one.
    pub relation: Relation,
    /// Version the update starts from, when it is not the installed one.
    pub wrong_base: Option<String>,
    /// Files copied over the game, when the release holds them directly.
    pub files: Option<usize>,
    pub replaced: usize,
    /// An installer runs, or may be in the archive: the whole game is copied before.
    pub may_copy: bool,
    pub game_size: u64,
    /// The disk has room for this copy.
    pub room_for_copy: bool,
}

/// A download applied after another one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUp {
    pub download_id: i64,
    pub title: String,
}

/// Choices of the user in the installation window.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallOptions {
    pub mode: InstallMode,
    /// The malicious behaviour reported is accepted.
    pub confirm_risk: bool,
    /// Applied over the installed game, instead of replacing it. By default, what the name
    /// of the release says.
    pub over_game: Option<bool>,
    /// Folder of the game that receives the files of an update that matches nothing.
    pub destination: Option<String>,
    /// No copy of the whole game before an installer.
    pub without_copy: bool,
    /// The version of the update does not suit the installed one, and is accepted.
    pub confirm_version: bool,
    /// Downloads applied over the game once this one is installed.
    pub then: Vec<i64>,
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
/// (the extraction and the backup check that their files fit).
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

/// The release of a download and the installed game it is for.
pub(crate) struct Subject {
    pub download: Download,
    release: Release,
    /// Installed version, when its folder is there.
    pub installed: Option<Installation>,
}

impl Subject {
    pub async fn read(state: &AppState, download_id: i64) -> CommandResult<Self> {
        let download = downloads::get(&state.db, download_id).await?;
        Ok(Self {
            release: releases::get(&state.db, download.release_id).await?,
            installed: installations::get_for_game(&state.db, download.game_id)
                .await?
                .filter(|installation| Path::new(&installation.path).is_dir()),
            download,
        })
    }

    /// Whether the release goes over the installed game: the choice of the user, or what
    /// the name of the release says. In doubt it does, which keeps the game.
    pub fn over_game(&self, choice: Option<bool>) -> bool {
        self.installed.is_some()
            && choice.unwrap_or_else(|| self.release.is_partial() || self.release.may_be_dlc())
    }

    /// Kind of the release applied over the game.
    fn kind(&self) -> ComponentKind {
        let is_dlc = self.release.release_type.as_deref() == Some("dlc_only");
        if is_dlc || self.release.may_be_dlc() {
            ComponentKind::Dlc
        } else {
            ComponentKind::Update
        }
    }

    /// Installation folder: the recorded one, even outside the games folder.
    async fn target(&self, state: &AppState) -> CommandResult<PathBuf> {
        match &self.installed {
            Some(installation) => Ok(PathBuf::from(&installation.path)),
            None => Ok(state
                .library_dir()
                .await?
                .join(gd_install::fsops::folder_name(&self.download.game_title))),
        }
    }

    /// Version an update starts from, when it is known not to be the installed one.
    fn wrong_base(&self, installation: &Installation) -> Option<String> {
        let from = self.release.from_version()?;
        let relation = installation
            .game_version()
            .relation(&GameVersion::new(Some(from.clone()), None));
        matches!(relation, Relation::Older | Relation::Newer).then_some(from)
    }
}

/// Folder of the game chosen by the user for the files of an update.
fn chosen_folder(game: &Path, destination: Option<&str>) -> CommandResult<Option<PathBuf>> {
    let Some(destination) = destination else {
        return Ok(None);
    };
    let folder = PathBuf::from(destination);
    let inside = folder.starts_with(game)
        && !folder
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir));
    if inside && folder.is_dir() {
        Ok(Some(folder))
    } else {
        Err(CommandError::new(
            "update.outside_game",
            "Choose a folder inside the folder of the game.",
        ))
    }
}

/// What the installation of a download would do. Nothing is written.
pub async fn preview(
    state: &AppState,
    download_id: i64,
    over_game: Option<bool>,
    destination: Option<String>,
) -> CommandResult<InstallPreviewView> {
    let subject = Subject::read(state, download_id).await?;
    let check = check(state, download_id).await?;
    let (content, excluded) = download_paths(&subject.download)?;
    let target = subject.target(state).await?;
    let is_chosen = over_game.is_some();
    let over_game = subject.over_game(over_game);
    let destination = chosen_folder(&target, destination.as_deref())?;
    let folder = target.clone();
    let installed = subject.installed.is_some();
    let (detected, not_empty, game_size, free) = tauri::async_runtime::spawn_blocking(move || {
        let detected = if over_game {
            gd_install::preview_overlay(&content, &excluded, &folder, destination.as_deref())
        } else {
            gd_install::preview(&content, &excluded).map(|preview| gd_install::OverlayPreview {
                preview,
                files: None,
                replaced: 0,
            })
        };
        (
            detected,
            !gd_install::fsops::is_empty_dir(&folder),
            if installed { size_of(&folder) } else { 0 },
            gd_install::platform::free_space(&folder),
        )
    })
    .await
    .map_err(|e| CommandError::internal(e.to_string()))?;
    let preview = detected.as_ref().map(|found| &found.preview);
    let installed = subject.installed.as_ref().map(|installation| {
        let version = installation.game_version();
        let released = subject.release.game_version();
        InstalledPreview {
            over_game,
            partial: subject.release.is_partial(),
            undecided: !is_chosen && subject.release.may_be_dlc(),
            dlc: over_game && subject.kind() == ComponentKind::Dlc,
            relation: version.relation(&released),
            version: version.label(),
            release_version: released.label(),
            wrong_base: over_game
                .then(|| subject.wrong_base(installation))
                .flatten(),
            files: detected.as_ref().and_then(|found| found.files),
            replaced: detected.as_ref().map_or(0, |found| found.replaced),
            may_copy: over_game && preview.is_some_and(|p| p.kind != InstallerKind::Portable),
            game_size,
            room_for_copy: free.is_none_or(|free| free > game_size),
        }
    });
    let then = if over_game {
        Vec::new()
    } else {
        follow_ups(state, &subject).await?
    };
    Ok(InstallPreviewView {
        download_id,
        kind: preview.map(|preview| preview.kind),
        entry: preview.map(|preview| preview.entry.display().to_string()),
        silent: preview.is_some_and(|preview| preview.silent),
        requires_administrator: preview.and_then(|preview| preview.requires_administrator),
        target: target.display().to_string(),
        target_not_empty: not_empty && installed.is_none(),
        check,
        needs_game: installed.is_none() && subject.release.is_partial(),
        installed,
        then,
    })
}

/// The updates and DLC of the game still in the download folder, in the order they are
/// applied: the updates that are not older than the game, then the DLC.
async fn follow_ups(state: &AppState, subject: &Subject) -> CommandResult<Vec<FollowUp>> {
    let base = subject.release.game_version();
    let mut updates = Vec::new();
    let mut dlc = Vec::new();
    // oldest download first
    for download in downloads::list_for_game(&state.db, subject.download.game_id)
        .await?
        .into_iter()
        .rev()
    {
        if download.id == subject.download.id
            || download.state != downloads::state::COMPLETED
            || download_paths(&download).is_err()
        {
            continue;
        }
        let release = releases::get(&state.db, download.release_id).await?;
        let version = release.game_version();
        let follow_up = FollowUp {
            download_id: download.id,
            title: download.release_title,
        };
        match release.release_type.as_deref() {
            Some("update_only")
                if !matches!(base.relation(&version), Relation::Older | Relation::Same) =>
            {
                updates.push((version, follow_up));
            }
            Some("dlc_only") => dlc.push(follow_up),
            _ => {}
        }
    }
    updates.sort_by(|(a, _), (b, _)| a.order(b).unwrap_or(std::cmp::Ordering::Equal));
    Ok(updates
        .into_iter()
        .map(|(_, follow_up)| follow_up)
        .chain(dlc)
        .collect())
}

/// Refuses an update that does not suit the installed version, until the user confirms.
fn check_version(subject: &Subject, confirmed: bool) -> CommandResult<()> {
    let Some(installation) = subject.installed.as_ref().filter(|_| !confirmed) else {
        return Ok(());
    };
    let relation = installation
        .game_version()
        .relation(&subject.release.game_version());
    let older = subject.kind() == ComponentKind::Update
        && matches!(relation, Relation::Same | Relation::Older);
    if older || subject.wrong_base(installation).is_some() {
        return Err(CommandError::new(
            "update.confirm_version",
            "This update does not suit the installed version: confirm it.",
        ));
    }
    Ok(())
}

/// Everything an installation needs once it was accepted.
struct Task {
    job: Arc<InstallJob>,
    subject: Subject,
    request: InstallRequest,
    /// Name of the backup folder of the installed version.
    backup: Option<String>,
    then: Vec<i64>,
}

/// Starts the installation of a download in the background.
pub async fn start(
    app: &AppHandle,
    download_id: i64,
    options: InstallOptions,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let subject = Subject::read(&state, download_id).await?;
    let download = &subject.download;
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
    if check.risky && !options.confirm_risk {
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
    crate::uninstall::refuse_if_busy(&state, download.game_id)?;
    let over_game = subject.over_game(options.over_game);
    if over_game {
        check_version(&subject, options.confirm_version)?;
    }
    let password =
        crate::protection::password(&state, download.id).map(gd_install::ArchivePassword::new);
    let (content, excluded) = download_paths(download)?;
    let target = subject.target(&state).await?;
    let parent = target.parent().unwrap_or(&target).to_path_buf();
    check_free_space(&state, &parent, download.total_size).await?;
    let mut backup = None;
    let scope = match &subject.installed {
        None => InstallScope::Complete,
        Some(installation) => {
            let (name, folder) = crate::backups::new_backup(&target)?;
            backup = Some(name);
            if over_game {
                InstallScope::Overlay(Overlay {
                    destination: chosen_folder(&target, options.destination.as_deref())?,
                    backup: Some(folder),
                    without_copy: options.without_copy,
                })
            } else {
                InstallScope::Replace(Replacement {
                    backup: folder,
                    installed_at: installed_since(installation),
                    written: written_files(&state, download.game_id).await?,
                })
            }
        }
    };
    let request = InstallRequest {
        source: content,
        work_dir: parent.join(WORK_FOLDER).join(download_id.to_string()),
        target,
        title: download.game_title.clone(),
        mode: options.mode,
        interactive_fallback: true,
        allow_elevation: true,
        run_as_invoker: false,
        installer_timeout: Some(INSTALLER_TIMEOUT),
        excluded,
        mount_images: true,
        password,
        scope,
    };
    let job = state
        .installs
        .begin(download.game_id, Some(download_id))
        .ok_or_else(|| {
            CommandError::new(
                "install.already_running",
                "This game is already being installed.",
            )
        })?;
    let _ = app.emit(events::INSTALL_PROGRESS, job.status());
    let task = Task {
        job,
        subject,
        request,
        backup,
        then: options.then,
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        run(&handle, task).await;
    });
    Ok(())
}

/// Moment the game was put in its folder. A game found by the analysis was there before:
/// its folder tells since when.
fn installed_since(installation: &Installation) -> i64 {
    let created = (installation.origin == installations::ORIGIN_SCAN)
        .then(|| std::fs::metadata(&installation.path).ok()?.created().ok())
        .flatten()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok());
    created.map_or(installation.installed_at, |created| {
        created.min(installation.installed_at)
    })
}

/// Files added to the game by its updates and DLC, with the time of each.
async fn written_files(state: &AppState, game_id: i64) -> CommandResult<Vec<(String, i64)>> {
    Ok(components::list(&state.db, game_id)
        .await?
        .into_iter()
        .flat_map(|component| {
            let at = component.installed_at;
            component.files.into_iter().map(move |file| (file, at))
        })
        .collect())
}

async fn run(app: &AppHandle, task: Task) {
    let state = app.state::<AppState>();
    // One installation at a time; the others wait here.
    let guard = state.install_lock.lock().await;
    let download = &task.subject.download;
    let request = &task.request;
    let game_id = download.game_id;
    tracing::info!(game_id, download_id = download.id, target = %request.target.display(), "installation started");
    let observer = JobObserver::new(app, task.job.clone());
    let blocking_request = request.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        gd_install::install(&blocking_request, &observer)
    })
    .await
    .unwrap_or_else(|error| Err(InstallError::Launch(error.to_string())));
    remove_empty(request.work_dir.parent());

    let title = download.game_title.clone();
    let finished = match result {
        Ok(outcome) => match record(&state, &task, &outcome).await {
            Ok(executable) => {
                let _ = games::set_status(&state.db, game_id, GameStatus::Installed, None).await;
                after_install(&state, download).await;
                crate::crossseed::after_install(app, download.id).await;
                record_activity(&state, &task, &outcome, executable.as_deref()).await;
                InstallFinished {
                    ok: true,
                    needs_executable: executable.is_none(),
                    outcome: match request.scope {
                        InstallScope::Overlay(_) => InstallEnd::Updated,
                        _ => InstallEnd::Game,
                    },
                    ..InstallFinished::new(game_id, title)
                }
            }
            Err(error) => {
                undo_unrecorded(&task, &outcome).await;
                failure(&state, &task, &error.code, &error.message).await
            }
        },
        Err(InstallError::Cancelled) if !is_left_changed(&task) => {
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::Installation,
                    format!("Installation of {title} cancelled"),
                )
                .game(game_id)
                .level(ActivityLevel::Warning)
                .data(json!({ "title": title, "cancelled": true })),
            )
            .await;
            InstallFinished {
                cancelled: true,
                code: Some(InstallError::Cancelled.code().to_owned()),
                ..InstallFinished::new(game_id, title)
            }
        }
        Err(error) => failure(&state, &task, error.code(), &error.to_string()).await,
    };
    drop(guard);
    state.installs.end(game_id);
    let _ = app.emit(events::INSTALL_FINISHED, &finished);
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    if finished.ok {
        start_next(app, &task).await;
    }
}

/// [`start`], called at the end of an installation: a named type, since the two functions
/// call each other.
fn start_after(
    app: &AppHandle,
    download_id: i64,
    options: InstallOptions,
) -> Pin<Box<dyn Future<Output = CommandResult<()>> + Send + '_>> {
    Box::pin(start(app, download_id, options))
}

/// Applies the next update of the list, once the game is installed.
async fn start_next(app: &AppHandle, task: &Task) {
    let Some((next, rest)) = task.then.split_first() else {
        return;
    };
    let options = InstallOptions {
        over_game: Some(true),
        // applied in the order they were chosen
        confirm_version: true,
        then: rest.to_vec(),
        ..InstallOptions::default()
    };
    if let Err(error) = start_after(app, *next, options).await {
        let state = app.state::<AppState>();
        let failed = failure(&state, task, &error.code, &error.message).await;
        let _ = app.emit(events::INSTALL_FINISHED, &failed);
    }
}

/// Records what was installed. Returns the program that starts the game: the one chosen
/// before while it exists, otherwise the one found.
async fn record(
    state: &AppState,
    task: &Task,
    outcome: &InstallOutcome,
) -> CommandResult<Option<String>> {
    let Task {
        subject, request, ..
    } = task;
    let game_id = subject.download.game_id;
    let path = request.target.display().to_string();
    let current = subject.installed.as_ref();
    let kept = current.and_then(|installation| {
        let executable = installation.executable.clone()?;
        crate::launcher::executable_path(&path, &executable)
            .is_file()
            .then(|| (executable, installation.arguments.clone()))
    });
    let found = || {
        let exe = outcome.executables.chosen()?;
        Some((exe.relative.clone(), exe.arguments.clone()))
    };
    let (executable, arguments) = kept.or_else(found).unzip();
    let backup = match (&task.backup, outcome.backed_up) {
        (Some(name), true) => components::snapshot(&state.db, game_id)
            .await?
            .map(|snapshot| (name.clone(), snapshot)),
        _ => None,
    };
    let release = &subject.release;
    if let InstallScope::Overlay(_) = request.scope {
        let kind = subject.kind();
        let version = release.game_version();
        let component = NewComponent {
            kind,
            title: subject.download.release_title.clone(),
            version: version.clone(),
            dlc_appid: release.dlc_appid().filter(|_| kind == ComponentKind::Dlc),
            download_id: Some(subject.download.id),
            backup,
        };
        // A fix without version leaves the one of the game; a numbered update changes it to
        // a version that is not known.
        let changed =
            kind == ComponentKind::Update && (version.is_known() || release.is_numbered_update());
        installations::update(
            &state.db,
            game_id,
            &component,
            changed.then_some(&version),
            executable.as_deref(),
        )
        .await?;
    } else {
        let (version, source) = installed_version(release, &request.target).await;
        installations::save(
            &state.db,
            &NewInstallation {
                game_id,
                download_id: Some(subject.download.id),
                path,
                executable: executable.clone(),
                arguments: arguments.flatten(),
                installer_kind: Some(outcome.kinds_label()),
                title: subject.download.release_title.clone(),
                version,
                version_source: Some(source),
                dlc_appid: release.dlc_appid().filter(|_| !release.is_partial()),
                backup,
                found_by_scan: false,
            },
        )
        .await?;
    }
    updates::prune(&state.db, game_id).await?;
    let installation = installation_of(state, game_id).await?;
    if let Err(error) = crate::backups::settle(state, &installation).await {
        // finished at the next start
        tracing::warn!(game_id, code = %error.code, message = %error.message, "backup not finished");
    }
    Ok(executable)
}

/// Puts the previous version back when the new one could not be recorded.
async fn undo_unrecorded(task: &Task, outcome: &InstallOutcome) {
    let folder = match &task.request.scope {
        InstallScope::Overlay(overlay) => overlay.backup.clone(),
        InstallScope::Replace(replacement) => Some(replacement.backup.clone()),
        InstallScope::Complete => None,
    };
    let Some(folder) = folder.filter(|_| outcome.backed_up) else {
        return;
    };
    let target = task.request.target.clone();
    let undone = tauri::async_runtime::spawn_blocking(move || {
        let backup = Backup::open(&folder)?;
        backup.restore(&target, &gd_install::progress::Silent)?;
        backup.delete();
        Ok::<_, InstallError>(())
    })
    .await;
    if !matches!(undone, Ok(Ok(()))) {
        // started again at the next start
        tracing::error!(?undone, "the previous version is not restored");
    }
}

async fn record_activity(
    state: &AppState,
    task: &Task,
    outcome: &InstallOutcome,
    executable: Option<&str>,
) {
    let download = &task.subject.download;
    let (action, message) = match (&task.request.scope, task.subject.kind()) {
        (InstallScope::Overlay(_), ComponentKind::Dlc) => ("dlc", "DLC installed for"),
        (InstallScope::Overlay(_), _) => ("updated", "Update installed for"),
        (InstallScope::Replace(_), _) => ("replaced", "New version installed for"),
        (InstallScope::Complete, _) => ("installed", "Installed:"),
    };
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Installation,
            format!("{message} {}", download.game_title),
        )
        .game(download.game_id)
        .level(ActivityLevel::Success)
        .data(json!({
            "title": download.game_title,
            "release": download.release_title,
            "action": action,
            "path": task.request.target.display().to_string(),
            "steps": outcome.kinds_label(),
            "interactive": outcome.interactive,
            "elevated": outcome.elevated,
            "executable": executable,
            "skipped": outcome.skipped,
            "carriedOver": outcome.carried_over,
            "notApplied": outcome.not_applied,
            "dropped": outcome
                .dropped
                .iter()
                .filter(|path| gd_install::fsops::is_link_file(Path::new(path)))
                .collect::<Vec<_>>(),
        })),
    )
    .await;
}

/// Whether a failed update may have left the game changed: its installer ran, and the user
/// refused the copy of the game.
fn is_left_changed(task: &Task) -> bool {
    let without_copy = matches!(
        &task.request.scope,
        InstallScope::Overlay(Overlay {
            without_copy: true,
            ..
        })
    );
    let installer_ran = lock(&task.job.progress).as_ref().is_some_and(|progress| {
        matches!(
            progress.phase,
            Phase::Installing | Phase::InstallingInteractive | Phase::WaitingElevation
        )
    });
    without_copy && installer_ran
}

async fn failure(state: &AppState, task: &Task, code: &str, message: &str) -> InstallFinished {
    let download = &task.subject.download;
    let game_id = download.game_id;
    let installed = task.subject.installed.is_some();
    tracing::warn!(game_id, code, message, "installation failed");
    // An installed game was put back as it was, unless it could not be.
    let broken = code == "install_restore_failed" || (installed && is_left_changed(task));
    let _ = if broken {
        games::set_status(&state.db, game_id, GameStatus::Error, Some(message)).await
    } else {
        games::set_transfer_status(&state.db, game_id, GameStatus::Error, Some(message))
            .await
            .map(|_| ())
    };
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Installation,
            format!("Installation of {} failed: {message}", download.game_title),
        )
        .game(game_id)
        .level(ActivityLevel::Error)
        .data(json!({ "title": download.game_title, "code": code, "error": message })),
    )
    .await;
    InstallFinished {
        code: Some(code.to_owned()),
        message: Some(message.to_owned()),
        outcome: if installed && !broken {
            InstallEnd::Restored
        } else {
            InstallEnd::Game
        },
        ..InstallFinished::new(game_id, download.game_title.clone())
    }
}

/// Version of a release just installed: the one of its name, or the one its GOG installer
/// wrote.
async fn installed_version(release: &Release, target: &Path) -> (GameVersion, VersionSource) {
    let named = release.game_version();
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
pub(crate) async fn installation_of(state: &AppState, game_id: i64) -> CommandResult<Installation> {
    installations::get_for_game(&state.db, game_id)
        .await?
        .ok_or_else(|| CommandError::new("install.not_installed", "This game is not installed."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_an_update_stay_in_the_game() {
        let root = std::env::temp_dir().join(format!("gd-chosen-{}", std::process::id()));
        let game = root.join("Hades");
        std::fs::create_dir_all(game.join("Data")).unwrap();
        std::fs::create_dir_all(root.join("Hades 2")).unwrap();
        let choose = |folder: PathBuf| chosen_folder(&game, Some(&folder.display().to_string()));
        assert_eq!(choose(game.join("Data")).unwrap(), Some(game.join("Data")));
        assert_eq!(choose(game.clone()).unwrap(), Some(game.clone()));
        assert_eq!(chosen_folder(&game, None).unwrap(), None);
        for refused in [
            root.join("Hades 2"),
            game.join("../Hades 2"),
            game.join("missing"),
            PathBuf::from("Data"),
        ] {
            assert_eq!(choose(refused).unwrap_err().code, "update.outside_game");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn options_have_defaults() {
        let options: InstallOptions =
            serde_json::from_value(json!({ "mode": "interactive", "overGame": true })).unwrap();
        assert_eq!(options.mode, InstallMode::Interactive);
        assert_eq!(options.over_game, Some(true));
        assert!(!options.confirm_risk && !options.without_copy && options.then.is_empty());
    }
}
