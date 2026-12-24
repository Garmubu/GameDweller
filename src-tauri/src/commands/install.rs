use std::path::{Path, PathBuf};

use gd_core::components::{self, Component};
use gd_core::games;
use gd_core::installations::{self, Installation, VersionSource};
use gd_core::updates;
use gd_core::version::GameVersion;
use gd_install::ExeSelection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

use crate::backups::{self, BackupView, BackupsOverview};
use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::installation::{
    self, InstallOptions, InstallPreviewView, InstallStatus, installation_of,
};
use crate::launcher;
use crate::state::AppState;
use crate::uninstall::{UninstallOutcome, UninstallPreview};

/// An installation with the resolved executable and the running state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallationView {
    #[serde(flatten)]
    pub installation: Installation,
    pub executable_path: Option<String>,
    pub executable_exists: bool,
    pub folder_exists: bool,
    pub running: bool,
    /// The base game, then the updates and DLC applied over it.
    pub components: Vec<Component>,
    /// The previous version, while it is kept.
    pub backup: Option<BackupView>,
}

#[tauri::command]
pub async fn install_preview(
    state: State<'_, AppState>,
    download_id: i64,
    over_game: Option<bool>,
    destination: Option<String>,
) -> CommandResult<InstallPreviewView> {
    installation::preview(&state, download_id, over_game, destination).await
}

#[tauri::command]
pub async fn install_start(
    app: AppHandle,
    download_id: i64,
    options: InstallOptions,
) -> CommandResult<()> {
    installation::start(&app, download_id, options).await
}

#[tauri::command]
pub async fn install_cancel(state: State<'_, AppState>, game_id: i64) -> CommandResult<bool> {
    Ok(state.installs.cancel(game_id))
}

#[tauri::command]
pub async fn install_status(state: State<'_, AppState>) -> CommandResult<Vec<InstallStatus>> {
    Ok(state.installs.snapshot())
}

#[tauri::command]
pub async fn installation_get(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Option<InstallationView>> {
    let Some(installation) = installations::get_for_game(&state.db, game_id).await? else {
        return Ok(None);
    };
    let executable = installation
        .executable
        .as_deref()
        .map(|exe| launcher::executable_path(&installation.path, exe));
    Ok(Some(InstallationView {
        executable_exists: executable.as_ref().is_some_and(|path| path.is_file()),
        executable_path: executable.map(|path| path.display().to_string()),
        folder_exists: Path::new(&installation.path).is_dir(),
        running: state.running.list().contains(&game_id),
        components: components::list(&state.db, game_id).await?,
        backup: backups::view(&state, &installation).await?,
        installation,
    }))
}

#[tauri::command]
pub async fn installation_executables(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<ExeSelection> {
    let installation = installation_of(&state, game_id).await?;
    let game = games::get(&state.db, game_id).await?;
    let folder = PathBuf::from(&installation.path);
    tauri::async_runtime::spawn_blocking(move || gd_install::find_executables(&folder, &game.title))
        .await
        .map_err(|e| CommandError::internal(e.to_string()))
}

/// Stores the executable relative to the installation folder when it is inside it.
fn normalize_executable(install_path: &Path, executable: &str) -> CommandResult<String> {
    let candidate = launcher::executable_path(&install_path.display().to_string(), executable);
    let is_exe = candidate
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    if !is_exe || !candidate.is_file() {
        return Err(CommandError::new(
            "install.invalid_executable",
            format!("{} is not a program file.", candidate.display()),
        ));
    }
    Ok(match candidate.strip_prefix(install_path) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => candidate.display().to_string(),
    })
}

#[tauri::command]
pub async fn installation_set_executable(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
    executable: String,
    arguments: Option<String>,
) -> CommandResult<Installation> {
    let installation = installation_of(&state, game_id).await?;
    let executable = normalize_executable(Path::new(&installation.path), &executable)?;
    let updated =
        installations::set_executable(&state.db, game_id, &executable, arguments.as_deref())
            .await?;
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(updated)
}

/// Changes the installed version of a game; nothing written means that it is not known.
#[tauri::command]
pub async fn installation_set_version(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
    version: String,
) -> CommandResult<Installation> {
    let version = if version.trim().is_empty() {
        GameVersion::default()
    } else {
        GameVersion::from_input(&version).ok_or_else(|| {
            CommandError::new(
                "install.invalid_version",
                "Write the version like 1.2.3, Build 12345 or 20231205.",
            )
        })?
    };
    let updated =
        installations::set_version(&state.db, game_id, &version, VersionSource::User).await?;
    updates::prune(&state.db, game_id).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(updated)
}

#[tauri::command]
pub async fn installation_open_folder(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<()> {
    let installation = installation_of(&state, game_id).await?;
    state
        .app
        .opener()
        .open_path(installation.path, None::<&str>)
        .map_err(|e| CommandError::new("app.open_failed", e.to_string()))
}

/// Forgets the installation (the files stay on disk) and puts the game back to the
/// status of its download.
#[tauri::command]
pub async fn installation_forget(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<()> {
    crate::uninstall::refuse_if_busy(&state, game_id)?;
    let installation = installation_of(&state, game_id).await?;
    backups::delete_for_game(&state, &installation).await?;
    installations::forget(&state.db, game_id).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(())
}

/// What the uninstallation of a game will delete (confirmation window).
#[tauri::command]
pub async fn installation_uninstall_preview(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<UninstallPreview> {
    crate::uninstall::preview(&state, game_id).await
}

/// Removes a game from the computer (its uninstaller, then its folder); the download is
/// kept. `confirmed_path` repeats the folder when it is outside the games folder.
#[tauri::command]
pub async fn installation_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
    confirmed_path: Option<String>,
) -> CommandResult<UninstallOutcome> {
    let outcome = crate::uninstall::uninstall(&state, game_id, confirmed_path).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(outcome)
}

/// Goes back to the version installed before the last update.
#[tauri::command]
pub async fn installation_roll_back(app: AppHandle, game_id: i64) -> CommandResult<()> {
    backups::roll_back(&app, game_id).await
}

/// Space taken by the previous versions of the games (Settings › Games).
#[tauri::command]
pub async fn backups_overview(state: State<'_, AppState>) -> CommandResult<BackupsOverview> {
    backups::overview(&state).await
}

/// Deletes the previous versions kept. Returns the bytes freed.
#[tauri::command]
pub async fn backups_delete(app: AppHandle, state: State<'_, AppState>) -> CommandResult<u64> {
    let freed = backups::delete_all(&state, false).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, ());
    Ok(freed)
}

#[tauri::command]
pub async fn game_launch(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<()> {
    let installation = installation_of(&state, game_id).await?;
    if state.installs.contains(game_id) {
        return Err(CommandError::new(
            "launch.installing",
            "This game is being updated: wait for the end.",
        ));
    }
    let executable = installation.executable.as_deref().ok_or_else(|| {
        CommandError::new(
            "launch.no_executable",
            "Choose the program that starts the game.",
        )
    })?;
    let path = launcher::executable_path(&installation.path, executable);
    if !path.is_file() {
        return Err(CommandError::new(
            "launch.missing_executable",
            format!("The program {} no longer exists.", path.display()),
        ));
    }
    launcher::launch(&app, game_id, path.clone(), installation.arguments.clone()).await?;
    let title = games::get(&state.db, game_id)
        .await
        .map(|game| game.title)
        .unwrap_or_default();
    gd_core::activity::record_quietly(
        &state.db,
        gd_core::activity::NewActivity::new(
            gd_core::activity::ActivityKind::GameLaunched,
            format!("{title} started"),
        )
        .game(game_id)
        .data(serde_json::json!({ "title": title, "executable": path.display().to_string() })),
    )
    .await;
    Ok(())
}

#[tauri::command]
pub async fn games_running(state: State<'_, AppState>) -> CommandResult<Vec<i64>> {
    Ok(state.running.list())
}
