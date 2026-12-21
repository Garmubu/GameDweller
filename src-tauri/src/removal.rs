//! Removal of a game from the library and from the computer: the installed game (as an
//! uninstallation), its downloads with their torrents and files, its work files, its
//! archive passwords and its history. When something cannot be deleted, the game stays in
//! the library with what is left ("Removal incomplete"), so that no file on the disk stops
//! being followed.

use std::path::PathBuf;
use std::time::Duration;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download};
use gd_core::folders;
use gd_core::games::{self, RemovalLeft};
use gd_core::installations;
use gd_core::security_reports;
use gd_install::uninstall;
use serde::Serialize;
use serde_json::json;
use tauri::Emitter;

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::installation::WORK_FOLDER;
use crate::state::AppState;
use crate::uninstall::{InstalledFolder, LISTED_FILES};

/// Attempts to delete a file in use, one second apart.
const REMOVE_ATTEMPTS: u32 = 3;
const REMOVE_PAUSE: Duration = Duration::from_secs(1);

/// Download states in which the torrent client is still working on the files.
const IN_PROGRESS: [&str; 6] = [
    downloads::state::PREPARING,
    downloads::state::METADATA,
    downloads::state::QUEUED,
    downloads::state::CHECKING,
    downloads::state::DOWNLOADING,
    downloads::state::STALLED,
];

/// Downloaded files of a game, before they are deleted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedFiles {
    pub name: String,
    /// Local path of the files, when known.
    pub path: Option<String>,
    pub size: u64,
}

/// What the removal of a game will delete.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPreview {
    pub installation: Option<InstalledFolder>,
    pub downloads: Vec<DownloadedFiles>,
}

/// Result of the removal of a game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalOutcome {
    /// The game left the library; otherwise `left` says what remains.
    pub removed: bool,
    /// Bytes freed.
    pub freed: u64,
    pub left: RemovalLeft,
    /// Torrents that stay in the client (it could not be reached): their files were deleted
    /// by GameDweller.
    pub torrents_in_client: Vec<String>,
}

/// Refuses while the game runs, is being installed or tested, or one of its downloads is in
/// progress: the message says what to stop first.
fn refuse_if_busy(state: &AppState, game_id: i64, downloads: &[Download]) -> CommandResult<()> {
    crate::uninstall::refuse_if_busy(state, game_id)?;
    if downloads
        .iter()
        .any(|download| IN_PROGRESS.contains(&download.state.as_str()))
    {
        return Err(CommandError::new(
            "library.download_running",
            "A download of this game is in progress: pause or delete it first.",
        ));
    }
    if state
        .tests
        .snapshot()
        .iter()
        .any(|test| test.game_id == game_id)
    {
        return Err(CommandError::new(
            "library.test_running",
            "An isolated test of this game is in progress: wait for its end or cancel it.",
        ));
    }
    Ok(())
}

/// Local path of the files of a download, when it exists.
fn local_files(download: &Download) -> Option<PathBuf> {
    download
        .content_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
}

/// What the removal of the game will delete.
pub async fn preview(state: &AppState, game_id: i64) -> CommandResult<RemovalPreview> {
    let downloads = downloads::list_for_game(&state.db, game_id).await?;
    refuse_if_busy(state, game_id, &downloads)?;
    let installation = match installations::get_for_game(&state.db, game_id).await? {
        Some(installation) => Some(crate::uninstall::installed_folder(state, &installation).await?),
        None => None,
    };
    let downloads = tauri::async_runtime::spawn_blocking(move || {
        downloads
            .iter()
            .map(|download| {
                let path = local_files(download);
                DownloadedFiles {
                    name: download.release_title.clone(),
                    size: path.as_deref().map_or_else(
                        || {
                            download
                                .total_size
                                .and_then(|size| u64::try_from(size).ok())
                                .unwrap_or(0)
                        },
                        uninstall::size_of,
                    ),
                    path: path.map(|path| path.display().to_string()),
                }
            })
            .collect()
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    Ok(RemovalPreview {
        installation,
        downloads,
    })
}

/// Files left after a step, added to what remains.
fn add_left(left: &mut RemovalLeft, files: Vec<PathBuf>) {
    left.file_count += files.len();
    let room = LISTED_FILES.saturating_sub(left.files.len());
    left.files.extend(
        files
            .iter()
            .take(room)
            .map(|path| path.display().to_string()),
    );
}

/// Deletes the files of a download, when the torrent client could not do it. Returns the
/// bytes freed, or `None` when GameDweller must not delete them (not strictly inside the
/// download folder of the torrent, or a protected folder).
async fn remove_downloaded_files(
    state: &AppState,
    download: &Download,
    files: PathBuf,
    left: &mut RemovalLeft,
) -> CommandResult<Option<u64>> {
    let Some(save_path) = download.save_path.as_deref().map(PathBuf::from) else {
        return Ok(None);
    };
    let mappings = state.settings.read().await.path_mappings.clone();
    let context = crate::commands::settings::folder_context(state, mappings).await?;
    let games_folder = state.library_dir().await?;
    if let Err(error) = folders::check_download_removal(&files, &save_path, &games_folder, &context)
    {
        tracing::warn!(path = %files.display(), %error, "downloaded files not deleted");
        return Ok(None);
    }
    let (freed, remaining) = tauri::async_runtime::spawn_blocking(move || {
        let size = uninstall::size_of(&files);
        let remaining = uninstall::remove_folder(&files, REMOVE_ATTEMPTS, REMOVE_PAUSE);
        (size.saturating_sub(uninstall::size_of(&files)), remaining)
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;
    add_left(left, remaining);
    Ok(Some(freed))
}

/// Work folders that GameDweller may have left for the downloads of a game (extraction,
/// password check, isolated tests).
async fn work_folders(
    state: &AppState,
    game_id: i64,
    downloads: &[Download],
) -> CommandResult<Vec<PathBuf>> {
    let work = state.library_dir().await?.join(WORK_FOLDER);
    let mut folders: Vec<PathBuf> = downloads
        .iter()
        .flat_map(|download| {
            [
                work.join(download.id.to_string()),
                work.join(format!("unlock-{}", download.id)),
            ]
        })
        .collect();
    for report in security_reports::list_for_game(&state.db, game_id).await? {
        folders.push(work.join(format!("test-{}", report.id)));
        folders.push(state.data_dir.join("tests").join(report.id.to_string()));
    }
    Ok(folders)
}

/// Removes the game from the library and from the computer. A folder outside the games
/// folder is deleted only when `confirmed_path` repeats it.
pub async fn remove(
    state: &AppState,
    game_id: i64,
    confirmed_path: Option<String>,
) -> CommandResult<RemovalOutcome> {
    let game = games::get(&state.db, game_id).await?;
    let game_downloads = downloads::list_for_game(&state.db, game_id).await?;
    refuse_if_busy(state, game_id, &game_downloads)?;
    let work = work_folders(state, game_id, &game_downloads).await?;
    let mut left = RemovalLeft::default();
    let mut freed = 0u64;
    let mut torrents_in_client = Vec::new();
    tracing::info!(game_id, "removal from the computer started");

    // 1. The installed game, as an uninstallation (the folder is checked first).
    if let Some(installation) = installations::get_for_game(&state.db, game_id).await? {
        let removal =
            crate::uninstall::remove_files(state, &installation, confirmed_path.as_deref()).await?;
        if let Some(error) = &removal.uninstaller_error {
            tracing::warn!(game_id, %error, "the uninstaller failed");
        }
        freed += removal.outcome.freed;
        if removal.outcome.left_count == 0 {
            installations::delete_for_game(&state.db, game_id).await?;
        } else {
            left.file_count += removal.outcome.left_count;
            left.files.extend(removal.outcome.left);
        }
    }

    // 2. The downloads: the torrent and its files through the client, by GameDweller
    //    when the client cannot do it.
    for download in &game_downloads {
        // the torrents sharing these files leave first, with their hard links
        crate::crossseed::remove_for_download(state, download.id).await;
        let client = state
            .client_of(download)
            .await
            .ok()
            .map(|(_, client)| client);
        let files = local_files(download);
        let size = files.as_deref().map_or(0, uninstall::size_of);
        let removed_by_client = match (&client, &download.client_hash) {
            (Some(client), Some(hash)) => match client.remove(hash, true).await {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(download_id = download.id, %error, "the client did not remove the torrent");
                    false
                }
            },
            // Never sent to a client: nothing to remove there.
            (_, None) => true,
            (None, Some(_)) => false,
        };
        let done = if removed_by_client {
            freed += size;
            true
        } else if let Some(files) = files {
            let before = left.file_count;
            match remove_downloaded_files(state, download, files.clone(), &mut left).await? {
                Some(bytes) => {
                    freed += bytes;
                    torrents_in_client.push(download.release_title.clone());
                    left.file_count == before
                }
                None => {
                    add_left(&mut left, vec![files]);
                    false
                }
            }
        } else if download.client_hash.is_some() && download.content_path.is_none() {
            // The client never reported where the files are.
            left.torrents.push(download.release_title.clone());
            false
        } else {
            // The files are already gone: only the torrent stays in the client.
            torrents_in_client.push(download.release_title.clone());
            true
        };
        if done {
            crate::protection::forget_password(state, download.id);
            downloads::delete(&state.db, download.id).await?;
        }
    }

    // 3. Work files left by an interrupted extraction, password check or test.
    tauri::async_runtime::spawn_blocking(move || {
        for folder in work {
            uninstall::remove_folder(&folder, 1, Duration::ZERO);
        }
    })
    .await
    .map_err(|error| CommandError::internal(error.to_string()))?;

    let _ = state.app.emit(events::DOWNLOADS_CHANGED, ());
    if !left.is_empty() {
        tracing::warn!(
            game_id,
            files = left.file_count,
            torrents = left.torrents.len(),
            "removal incomplete"
        );
        games::set_removal(&state.db, game_id, Some(&left)).await?;
        let _ = state.app.emit(events::LIBRARY_CHANGED, game_id);
        return Ok(RemovalOutcome {
            removed: false,
            freed,
            left,
            torrents_in_client,
        });
    }

    // 4. The history of the game, then the game (its releases, reports and remaining
    //    rows are deleted with it). One event says what was removed.
    activity::delete_for_game(&state.db, game_id).await?;
    games::delete(&state.db, game_id).await?;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::GameRemoved,
            format!(
                "{} removed and deleted from the computer ({freed} bytes freed)",
                game.title
            ),
        )
        .level(ActivityLevel::Success)
        .data(json!({ "title": game.title, "freed": freed, "deleted": true })),
    )
    .await;
    let _ = state.app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(RemovalOutcome {
        removed: true,
        freed,
        left,
        torrents_in_client,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_files_are_counted_and_listed_up_to_the_limit() {
        let mut left = RemovalLeft::default();
        add_left(
            &mut left,
            (0..15).map(|i| PathBuf::from(format!("a{i}"))).collect(),
        );
        add_left(
            &mut left,
            (0..15).map(|i| PathBuf::from(format!("b{i}"))).collect(),
        );
        assert_eq!(left.file_count, 30);
        assert_eq!(left.files.len(), LISTED_FILES);
        assert_eq!(left.files[15], "b0");
        assert!(!left.is_empty());
    }
}
