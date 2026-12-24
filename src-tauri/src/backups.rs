//! Backups of the installed games, made before their updates: where they are, the way back
//! to the previous version, their end after 14 days, and the repair of an update that was
//! interrupted. What a backup holds is in `gd_install::backup`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gd_common::time::civil_from_days;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::components::{self, Component};
use gd_core::games::{self, GameStatus};
use gd_core::installations::{self, Installation};
use gd_core::time::now_ms;
use gd_install::backup::{self, Backup, BackupKind, BackupStatus};
use gd_install::progress::Silent;
use gd_install::uninstall::size_of;
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Folder of GameDweller beside the installed games. The analysis of the games folder does
/// not read the folders whose name begins with a dot.
const DATA_FOLDER: &str = ".gamedweller";
const BACKUPS_FOLDER: &str = "backups";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Days a backup is kept.
const RETENTION_DAYS: i64 = 14;
const EXPIRY_CHECK: Duration = Duration::from_secs(12 * 60 * 60);

/// Backup that brings back the previous version of a game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupView {
    /// Version it brings back, when known.
    pub version: Option<String>,
    pub build: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub size: u64,
    /// The previous version is a whole folder, set aside: the saved games are taken over.
    pub whole_folder: bool,
}

/// Space taken by the backups of every game.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupsOverview {
    pub games: usize,
    pub size: u64,
    pub retention_days: i64,
}

/// Folder of the backups of a game: beside the game, so that a file is moved there without
/// being copied.
fn folder_of(game: &Path) -> Option<PathBuf> {
    let name = game.file_name()?;
    Some(
        game.parent()?
            .join(DATA_FOLDER)
            .join(BACKUPS_FOLDER)
            .join(name),
    )
}

/// Name and folder of a new backup of a game.
pub fn new_backup(game: &Path) -> CommandResult<(String, PathBuf)> {
    let folder = folder_of(game).ok_or_else(|| {
        CommandError::new(
            "update.no_backup_folder",
            "The previous version cannot be kept beside this game.",
        )
    })?;
    let seconds = now_ms() / 1000;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let time = seconds.rem_euclid(86_400);
    let name = format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        time / 3600,
        time / 60 % 60,
        time % 60
    );
    Ok((name.clone(), folder.join(name)))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::internal(error.to_string()))
}

/// The content of a game whose backup is kept, with the folder of this backup.
async fn kept_backup(
    state: &AppState,
    installation: &Installation,
) -> CommandResult<Option<(Component, PathBuf)>> {
    let Some(folder) = folder_of(Path::new(&installation.path)) else {
        return Ok(None);
    };
    Ok(components::list(&state.db, installation.game_id)
        .await?
        .into_iter()
        .rev()
        .find_map(|component| {
            let folder = folder.join(component.backup.as_ref()?);
            Some((component, folder))
        }))
}

/// The backup of a game, shown on its page.
pub async fn view(
    state: &AppState,
    installation: &Installation,
) -> CommandResult<Option<BackupView>> {
    let Some((component, folder)) = kept_backup(state, installation).await? else {
        return Ok(None);
    };
    let Some(previous) = components::previous(&state.db, component.id).await? else {
        return Ok(None);
    };
    let version = previous.game_version();
    blocking(move || {
        let backup = Backup::open(&folder).ok()?;
        Some(BackupView {
            version: version.version,
            build: version.build,
            created_at: backup.created_at(),
            expires_at: backup.created_at() + RETENTION_DAYS * DAY_MS,
            size: size_of(&folder),
            whole_folder: backup.kind() == BackupKind::Folder,
        })
    })
    .await
}

/// After an update: the backup waits for the user, and the older ones of the game go (one
/// is kept per game, and an older one does not fit the files any more).
pub async fn settle(state: &AppState, installation: &Installation) -> CommandResult<()> {
    let game = PathBuf::from(&installation.path);
    let kept = kept_backup(state, installation).await?;
    if let Some((component, folder)) = &kept {
        let (folder, target) = (folder.clone(), game.clone());
        let added = blocking(move || Backup::open(&folder)?.finish(&target)).await??;
        components::set_files(&state.db, component.id, &added).await?;
    }
    let kept_id = kept.as_ref().map(|(component, _)| component.id);
    components::clear_backups(&state.db, installation.game_id, kept_id).await?;
    let kept_folder = kept.map(|(_, folder)| folder);
    blocking(move || delete_others(&game, kept_folder.as_deref())).await
}

/// Deletes the backups of a game, except one.
fn delete_others(game: &Path, kept: Option<&Path>) {
    let Some(folder) = folder_of(game) else {
        return;
    };
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if Some(path.as_path()) != kept && !backup::delete_folder(&path) {
            tracing::warn!(path = %path.display(), "a backup was not deleted");
        }
    }
    // The folders of GameDweller do not stay empty.
    for folder in folder.ancestors().take(3) {
        if std::fs::remove_dir(folder).is_err() {
            break;
        }
    }
}

/// Deletes the backups of a game that leaves the computer or the library. Returns the
/// bytes freed.
pub async fn delete_for_game(state: &AppState, installation: &Installation) -> CommandResult<u64> {
    components::clear_backups(&state.db, installation.game_id, None).await?;
    let game = PathBuf::from(&installation.path);
    blocking(move || {
        let size = size_for_game(&game);
        delete_others(&game, None);
        size.saturating_sub(size_for_game(&game))
    })
    .await
}

/// Space taken by the backups of a game.
pub fn size_for_game(game: &Path) -> u64 {
    folder_of(game).map_or(0, |folder| size_of(&folder))
}

/// Space taken by the backups of every game.
pub async fn overview(state: &AppState) -> CommandResult<BackupsOverview> {
    let installed = installations::list(&state.db).await?;
    blocking(move || {
        installed
            .iter()
            .map(|installation| size_for_game(Path::new(&installation.path)))
            .filter(|size| *size > 0)
            .fold(
                BackupsOverview {
                    retention_days: RETENTION_DAYS,
                    ..BackupsOverview::default()
                },
                |total, size| BackupsOverview {
                    games: total.games + 1,
                    size: total.size + size,
                    ..total
                },
            )
    })
    .await
}

/// Deletes the backups of the games that are not being changed: all of them, or those
/// older than the time they are kept. Returns the bytes freed.
pub async fn delete_all(state: &AppState, only_expired: bool) -> CommandResult<u64> {
    let mut freed = 0;
    for installation in installations::list(&state.db).await? {
        if state.installs.contains(installation.game_id) {
            continue;
        }
        // A folder that is not recorded may hold a game that could not be restored yet.
        let Some((_, folder)) = kept_backup(state, &installation).await? else {
            continue;
        };
        if only_expired {
            let limit = now_ms() - RETENTION_DAYS * DAY_MS;
            let recent = blocking(move || {
                Backup::open(&folder).is_ok_and(|backup| backup.created_at() > limit)
            })
            .await?;
            if recent {
                continue;
            }
        }
        freed += delete_for_game(state, &installation).await?;
    }
    Ok(freed)
}

/// Goes back to the previous version of a game.
pub async fn roll_back(app: &AppHandle, game_id: i64) -> CommandResult<()> {
    let state = app.state::<AppState>();
    crate::uninstall::refuse_if_busy(&state, game_id)?;
    let installation = crate::installation::installation_of(&state, game_id).await?;
    let no_backup = || {
        CommandError::new(
            "update.no_backup",
            "The previous version of this game is not kept any more.",
        )
    };
    let (component, folder) = kept_backup(&state, &installation)
        .await?
        .ok_or_else(no_backup)?;
    let previous = components::previous(&state.db, component.id)
        .await?
        .ok_or_else(no_backup)?;
    let job = state
        .installs
        .begin(game_id, component.download_id)
        .ok_or_else(|| {
            CommandError::new(
                "install.already_running",
                "This game is already being installed.",
            )
        })?;
    let observer = crate::installation::JobObserver::new(app, job);
    let target = PathBuf::from(&installation.path);
    let backup_folder = folder.clone();
    let result = async {
        let kept = blocking(move || {
            Backup::open(&backup_folder).and_then(|mut backup| backup.roll_back(&target, &observer))
        })
        .await??;
        components::restore(&state.db, game_id, &previous).await?;
        delete_for_game(&state, &installation).await?;
        CommandResult::Ok(kept)
    }
    .await;
    state.installs.end(game_id);
    let title = games::get(&state.db, game_id)
        .await
        .map(|game| game.title)
        .unwrap_or_default();
    if let Ok(kept) = &result {
        tracing::info!(game_id, kept = kept.len(), "previous version restored");
        let version = previous.game_version().label();
        activity::record_quietly(
            &state.db,
            NewActivity::new(
                ActivityKind::Installation,
                format!("{title} is back to its previous version"),
            )
            .game(game_id)
            .level(ActivityLevel::Success)
            .data(json!({
                "title": title,
                "action": "rolled_back",
                "version": version,
                "carriedOver": kept,
            })),
        )
        .await;
    }
    let _ = app.emit(
        events::INSTALL_FINISHED,
        &crate::installation::InstallFinished::rolled_back(game_id, title, result.is_ok()),
    );
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    result.map(|_| ())
}

/// Finishes or undoes the updates interrupted by the end of GameDweller, before the games
/// folder is read.
pub async fn recover(app: &AppHandle) {
    let state = app.state::<AppState>();
    let installed = match installations::list(&state.db).await {
        Ok(installed) => installed,
        Err(error) => {
            tracing::warn!(%error, "cannot look for interrupted updates");
            return;
        }
    };
    for installation in installed {
        let Some(folder) = folder_of(Path::new(&installation.path)) else {
            continue;
        };
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if let Err(error) = recover_one(app, &installation, &entry.path()).await {
                tracing::error!(
                    game_id = installation.game_id,
                    code = %error.code,
                    message = %error.message,
                    "the previous version of a game is not restored"
                );
                let _ = games::set_status(
                    &state.db,
                    installation.game_id,
                    GameStatus::Error,
                    Some(error.message.as_str()),
                )
                .await;
            }
        }
    }
}

async fn recover_one(
    app: &AppHandle,
    installation: &Installation,
    folder: &Path,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let recorded = components::list(&state.db, installation.game_id)
        .await?
        .into_iter()
        .find(|component| component.backup.is_some() && component.backup == name);
    let Ok(mut found) = Backup::open(folder) else {
        // The state is written before the game is touched: without it nothing was changed.
        tracing::warn!(folder = %folder.display(), "backup without a readable state");
        let folder = folder.to_path_buf();
        return blocking(move || {
            if size_of(&folder) == 0 {
                backup::delete_folder(&folder);
            }
        })
        .await;
    };
    let target = PathBuf::from(&installation.path);
    match (found.status(), recorded) {
        (BackupStatus::Done, Some(_)) => return Ok(()),
        // The update was recorded: only its end is missing.
        (BackupStatus::Running, Some(_)) => return settle(&state, installation).await,
        (BackupStatus::Restoring, recorded) => {
            blocking(move || found.roll_back(&target, &Silent)).await??;
            if let Some(component) = recorded
                && let Some(previous) = components::previous(&state.db, component.id).await?
            {
                components::restore(&state.db, installation.game_id, &previous).await?;
            }
        }
        (BackupStatus::Running, None) => {
            blocking(move || found.restore(&target, &Silent)).await??;
            let title = games::get(&state.db, installation.game_id)
                .await
                .map(|game| game.title)
                .unwrap_or_default();
            tracing::warn!(game_id = installation.game_id, "interrupted update undone");
            activity::record_quietly(
                &state.db,
                NewActivity::new(
                    ActivityKind::Installation,
                    format!("The update of {title} was interrupted: previous version restored"),
                )
                .game(installation.game_id)
                .level(ActivityLevel::Warning)
                .data(json!({ "title": title, "action": "interrupted" })),
            )
            .await;
        }
        // Forgotten with its installation.
        (BackupStatus::Done, None) => {}
    }
    let folder = folder.to_path_buf();
    blocking(move || backup::delete_folder(&folder)).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, installation.game_id);
    Ok(())
}

/// Deletes the expired backups, at startup then twice a day.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            match delete_all(&app.state::<AppState>(), true).await {
                Ok(0) => {}
                Ok(freed) => tracing::info!(freed, "expired backups deleted"),
                Err(error) => tracing::warn!(code = %error.code, "cannot delete the backups"),
            }
            tokio::time::sleep(EXPIRY_CHECK).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backups_are_beside_the_game() {
        let game = Path::new("/games/Hades");
        let folder = folder_of(game).unwrap();
        assert_eq!(folder, Path::new("/games/.gamedweller/backups/Hades"));
        let (name, path) = new_backup(game).unwrap();
        assert_eq!(name.len(), 15);
        assert_eq!(path, folder.join(&name));
        assert_eq!(folder_of(Path::new("/")), None);
    }

    #[test]
    fn older_backups_leave_no_empty_folder() {
        let root = std::env::temp_dir().join(format!("gd-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("Hades");
        let folder = folder_of(&game).unwrap();
        for name in ["a", "b"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
            std::fs::write(folder.join(name).join("x"), b"1234").unwrap();
        }
        assert_eq!(size_for_game(&game), 8);
        delete_others(&game, Some(&folder.join("b")));
        assert!(!folder.join("a").exists() && folder.join("b").exists());
        delete_others(&game, None);
        assert!(root.is_dir() && !root.join(DATA_FOLDER).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
