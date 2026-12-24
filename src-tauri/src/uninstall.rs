//! Removal of an installed game from the computer: the uninstaller left by its installer,
//! then what remains in its folder. The download is kept, so that the game can be
//! installed again without downloading it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads;
use gd_core::folders;
use gd_core::games;
use gd_core::installations::{self, Installation};
use gd_install::uninstall::{self, Uninstaller};
use serde::Serialize;
use serde_json::json;

use crate::error::{CommandError, CommandResult};
use crate::installation::installation_of;
use crate::state::AppState;

/// Attempts to delete a file in use, one second apart.
const REMOVE_ATTEMPTS: u32 = 3;
const REMOVE_PAUSE: Duration = Duration::from_secs(1);
/// Files left listed at most.
pub const LISTED_FILES: usize = 20;

/// Folder of an installed game, before it is deleted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledFolder {
    pub path: String,
    /// Size of the folder and of the backups of the game, in bytes.
    pub size: u64,
    /// The folder is inside the games folder; otherwise the user confirms its full path.
    pub in_games_folder: bool,
    /// Installer whose uninstaller runs first (`inno_setup`, `nsis`, `msi`).
    pub uninstaller: Option<String>,
}

/// What the uninstallation of a game will delete.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPreview {
    #[serde(flatten)]
    pub folder: InstalledFolder,
    /// A completed download is kept: the game can be installed again without downloading.
    pub download_kept: bool,
}

/// Result of the deletion of the files of a game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallOutcome {
    /// Bytes freed.
    pub freed: u64,
    /// Files that could not be deleted, the first ones (the installation is kept). Empty
    /// when the folder is gone.
    pub left: Vec<String>,
    pub left_count: usize,
}

/// Files of a game removed from the computer.
pub struct Removal {
    pub outcome: UninstallOutcome,
    /// Why the uninstaller failed (the folder was deleted anyway).
    pub uninstaller_error: Option<String>,
}

/// Refuses while the game runs or is being installed.
pub fn refuse_if_busy(state: &AppState, game_id: i64) -> CommandResult<()> {
    if state.running.list().contains(&game_id) {
        return Err(CommandError::new(
            "launch.already_running",
            "This game is running.",
        ));
    }
    if state.installs.contains(game_id) {
        return Err(CommandError::new(
            "install.already_running",
            "An installation of this game is already in progress.",
        ));
    }
    Ok(())
}

/// Checks the folder before it is deleted (never a system, user, data, program or
/// download folder, nor the games folder itself); `true` when it is in the games folder.
pub async fn check_folder(state: &AppState, folder: &Path) -> CommandResult<bool> {
    let mappings = state.settings.read().await.path_mappings.clone();
    let context = crate::commands::settings::folder_context(state, mappings).await?;
    let games_folder = state.library_dir().await?;
    folders::check_removal(folder, &games_folder, &context).map_err(|error| {
        let shown = folder.display().to_string();
        tracing::warn!(folder = %shown, %error, "folder not deleted");
        CommandError::new(
            "uninstall.refused",
            format!("GameDweller does not delete {shown}: {error}"),
        )
        .with_detail(Some(shown))
    })
}

/// The folder of an installed game: checked, measured, with its uninstaller.
pub async fn installed_folder(
    state: &AppState,
    installation: &Installation,
) -> CommandResult<InstalledFolder> {
    let folder = PathBuf::from(&installation.path);
    let in_games_folder = check_folder(state, &folder).await?;
    let kind = installation.installer_kind.clone();
    let (size, uninstaller) = tauri::async_runtime::spawn_blocking(move || {
        let uninstaller = Uninstaller::find(&folder, kind.as_deref());
        let size = uninstall::size_of(&folder) + crate::backups::size_for_game(&folder);
        (size, uninstaller)
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(InstalledFolder {
        path: installation.path.clone(),
        size,
        in_games_folder,
        uninstaller: uninstaller.map(|found| found.kind().as_str().to_owned()),
    })
}

/// What the uninstallation of the game will delete.
pub async fn preview(state: &AppState, game_id: i64) -> CommandResult<UninstallPreview> {
    refuse_if_busy(state, game_id)?;
    let installation = installation_of(state, game_id).await?;
    let download_kept = downloads::list_for_game(&state.db, game_id)
        .await?
        .iter()
        .any(|download| download.state == downloads::state::COMPLETED);
    Ok(UninstallPreview {
        folder: installed_folder(state, &installation).await?,
        download_kept,
    })
}

/// Deletes the files of an installed game: its uninstaller (when its installer left one),
/// then its folder and its backups. A folder outside the games folder is deleted only when
/// `confirmed_path` repeats it.
pub async fn remove_files(
    state: &AppState,
    installation: &Installation,
    confirmed_path: Option<&str>,
) -> CommandResult<Removal> {
    let folder = PathBuf::from(&installation.path);
    let in_games_folder = check_folder(state, &folder).await?;
    if !in_games_folder && confirmed_path != Some(installation.path.as_str()) {
        return Err(CommandError::new(
            "uninstall.confirm_outside",
            "This folder is outside the games folder: confirm its deletion.",
        )
        .with_detail(Some(installation.path.clone())));
    }
    let kind = installation.installer_kind.clone();
    tracing::info!(game_id = installation.game_id, folder = %folder.display(), "uninstallation started");
    let mut removal = tauri::async_runtime::spawn_blocking(move || {
        let size = uninstall::size_of(&folder);
        let uninstaller_error = Uninstaller::find(&folder, kind.as_deref()).and_then(|found| {
            match found.run(&folder) {
                Ok(0) => None,
                Ok(code) => Some(format!("exit code {code}")),
                Err(error) => Some(error.to_string()),
            }
        });
        let left = uninstall::remove_folder(&folder, REMOVE_ATTEMPTS, REMOVE_PAUSE);
        let freed = size.saturating_sub(uninstall::size_of(&folder));
        Removal {
            outcome: UninstallOutcome {
                freed,
                left_count: left.len(),
                left: left
                    .iter()
                    .take(LISTED_FILES)
                    .map(|path| path.display().to_string())
                    .collect(),
            },
            uninstaller_error,
        }
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    if removal.outcome.left_count == 0 {
        removal.outcome.freed += crate::backups::delete_for_game(state, installation).await?;
    }
    Ok(removal)
}

/// Removes the game from the computer and puts it back to the status of its download.
pub async fn uninstall(
    state: &AppState,
    game_id: i64,
    confirmed_path: Option<String>,
) -> CommandResult<UninstallOutcome> {
    refuse_if_busy(state, game_id)?;
    let installation = installation_of(state, game_id).await?;
    let title = games::get(&state.db, game_id)
        .await
        .map(|game| game.title)
        .unwrap_or_default();
    let removal = remove_files(state, &installation, confirmed_path.as_deref()).await?;
    if let Some(error) = &removal.uninstaller_error {
        tracing::warn!(game_id, %error, "the uninstaller failed");
        activity::record_quietly(
            &state.db,
            NewActivity::new(
                ActivityKind::Uninstallation,
                format!("The uninstaller of {title} failed: {error}"),
            )
            .level(ActivityLevel::Warning)
            .game(game_id)
            .data(json!({ "title": title, "uninstallerError": error })),
        )
        .await;
    }
    let outcome = removal.outcome;
    if outcome.left_count > 0 {
        return Ok(outcome);
    }
    installations::forget(&state.db, game_id).await?;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Uninstallation,
            format!("{title} uninstalled ({} bytes freed)", outcome.freed),
        )
        .level(ActivityLevel::Success)
        .game(game_id)
        .data(json!({ "title": title, "freed": outcome.freed })),
    )
    .await;
    Ok(outcome)
}
