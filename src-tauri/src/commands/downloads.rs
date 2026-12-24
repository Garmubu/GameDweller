use std::sync::Arc;
use std::time::Duration;

use gd_clients::{AddOptions, ClientError, TorrentClient, TorrentFile, TorrentSource, Tracker};
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download, state};
use gd_core::games::{self, GameStatus};
use gd_core::indexers;
use gd_core::protected_releases::Source;
use gd_core::releases;
use gd_indexers::download::TorrentPayload;
use gd_indexers::magnet::magnet_info_hash;
use gd_security::file_rules::{FileEntry, check_files};
use gd_security::torrent_meta::parse_torrent;
use gd_torrent::BuiltinView;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::indexing;
use crate::state::AppState;

/// Time allowed to receive the metadata of a magnet link.
const METADATA_TIMEOUT: Duration = Duration::from_secs(180);
const TAG: &str = "gamedweller";

/// Sends a release to the torrent client.
///
/// The torrent is added stopped (or, for a magnet, stopped as soon as its metadata is
/// received); dangerous files are then excluded and the transfer started in the background.
#[tauri::command]
pub async fn download_release(
    app: AppHandle,
    state: State<'_, AppState>,
    release_id: i64,
) -> CommandResult<Download> {
    let release = releases::get(&state.db, release_id).await?;
    let game = games::get(&state.db, release.game_id).await?;
    let (client_config, client) = state.torrent_client().await?;
    client.ensure_category(&client_config.category).await?;

    // Retrieve the torrent: the indexer link (with its secrets restored) or the magnet.
    let payload = match (&release.link, &release.magnet) {
        (Some(link), _) => {
            let indexer = match release.indexer_id {
                Some(id) => indexers::get(&state.db, id).await.ok(),
                None => None,
            };
            match indexing::fetch_release(&state, indexer.as_ref(), link).await {
                Ok(payload) => payload,
                Err(error) => match &release.magnet {
                    Some(magnet) => {
                        tracing::warn!(code = %error.code, "torrent link failed, using the magnet link");
                        TorrentPayload::Magnet(magnet.clone())
                    }
                    None => return Err(error),
                },
            }
        }
        (None, Some(magnet)) => TorrentPayload::Magnet(magnet.clone()),
        (None, None) => {
            return Err(CommandError::new(
                "download.no_link",
                "This release has no download link.",
            ));
        }
    };

    let (hash, source, is_magnet) = match payload {
        TorrentPayload::File { name, bytes } => {
            let meta = parse_torrent(&bytes).map_err(|e| {
                CommandError::new(
                    "download.invalid_torrent",
                    format!("The indexer did not return a valid torrent file: {e}"),
                )
            })?;
            (meta.info_hash, TorrentSource::File { name, bytes }, false)
        }
        TorrentPayload::Magnet(magnet) => {
            let hash = magnet_info_hash(&magnet).ok_or_else(|| {
                CommandError::new(
                    "download.invalid_magnet",
                    "The magnet link has no info hash.",
                )
            })?;
            (hash, TorrentSource::Magnet(magnet), true)
        }
    };

    let options = AddOptions {
        category: client_config.category.clone(),
        tags: vec![TAG.to_owned()],
        stopped: !is_magnet,
        stop_after_metadata: is_magnet,
        info_hash: Some(hash.clone()),
    };
    if let Err(error) = client.add(source, &options).await {
        // qBittorrent refuses torrents it already has: reuse the existing one.
        let existing = client
            .statuses(std::slice::from_ref(&hash))
            .await
            .unwrap_or_default();
        if existing.is_empty() {
            return Err(error.into());
        }
    }

    let download =
        downloads::insert(&state.db, release_id, game.id, client_config.id, &hash).await?;
    releases::set_info_hash(&state.db, release_id, &hash).await?;
    games::set_transfer_status(&state.db, game.id, GameStatus::Downloading, None).await?;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::ReleaseSent,
            format!("{} sent to the torrent client", release.title),
        )
        .game(game.id)
        .data(json!({ "title": game.title, "release": release.title })),
    )
    .await;
    let _ = app.emit(events::LIBRARY_CHANGED, game.id);
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        prepare_download(handle, download.id, hash, is_magnet).await;
    });
    Ok(download)
}

/// Waits for the file list, excludes dangerous files and starts the transfer.
async fn prepare_download(app: AppHandle, download_id: i64, hash: String, is_magnet: bool) {
    let state = app.state::<AppState>();
    let result = apply_file_rules(&state, download_id, &hash, is_magnet).await;
    if let Err(error) = result {
        tracing::warn!(download_id, %error, "download preparation failed");
        let _ = downloads::set_state(
            &state.db,
            download_id,
            state::ERROR,
            Some(error.message.as_str()),
        )
        .await;
        if let Ok(download) = downloads::get(&state.db, download_id).await {
            let _ = games::set_transfer_status(
                &state.db,
                download.game_id,
                GameStatus::Error,
                Some(error.message.as_str()),
            )
            .await;
            activity::record_quietly(
                &state.db,
                NewActivity::new(ActivityKind::DownloadFailed, error.message.clone())
                    .game(download.game_id)
                    .level(ActivityLevel::Error)
                    .data(json!({ "title": download.game_title, "error": error.message })),
            )
            .await;
            let _ = app.emit(events::LIBRARY_CHANGED, download.game_id);
        }
    }
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());
}

async fn apply_file_rules(
    state: &AppState,
    download_id: i64,
    hash: &str,
    is_magnet: bool,
) -> CommandResult<()> {
    let download = downloads::get(&state.db, download_id).await?;
    let (_, client) = state.client_of(&download).await?;
    let capabilities = client.capabilities();
    let deadline = tokio::time::Instant::now() + METADATA_TIMEOUT;
    let mut waiting_reported = false;
    let files = loop {
        let files = client.files(hash).await.unwrap_or_default();
        if !files.is_empty() {
            break files;
        }
        if tokio::time::Instant::now() > deadline {
            return Err(CommandError::new(
                "download.metadata_timeout",
                "The torrent metadata could not be retrieved (no peers?).",
            ));
        }
        if !waiting_reported {
            downloads::set_state(&state.db, download_id, state::METADATA, None).await?;
            waiting_reported = true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };

    // Clients that cannot stop a magnet by themselves download it to get the file list:
    // stop it before anything else is received.
    if is_magnet && !capabilities.stop_after_metadata {
        client.stop(hash).await?;
    }

    let entries: Vec<FileEntry> = files
        .iter()
        .map(|file| FileEntry {
            index: file.index,
            path: file.name.clone(),
            size: file.size,
        })
        .collect();
    let check = check_files(&entries);
    let findings = serde_json::to_value(&check.findings).unwrap_or_default();
    downloads::set_file_check(&state.db, download_id, &check.excluded_paths, &findings).await?;
    let mut download = downloads::get(&state.db, download_id).await?;
    if let Some(note) = check.password_note.as_deref() {
        // Probably a password-protected archive: labelled, the download continues.
        if let Err(error) =
            crate::protection::mark(&state.db, &download, Source::Note, Some(note)).await
        {
            tracing::warn!(%error, "cannot label the protected release");
        }
        download = downloads::get(&state.db, download_id).await?;
    }

    if !check.findings.is_empty() {
        activity::record_quietly(
            &state.db,
            NewActivity::new(
                ActivityKind::ReleaseSent,
                format!(
                    "{} file(s) excluded from {}",
                    check.excluded.len(),
                    download.release_title
                ),
            )
            .game(download.game_id)
            .level(ActivityLevel::Warning)
            .data(json!({
                "title": download.game_title,
                "release": download.release_title,
                "excluded": check.excluded_paths,
                "findings": findings,
            })),
        )
        .await;
    }

    if check.excludes_everything(entries.len()) {
        client.stop(hash).await?;
        downloads::set_state(
            &state.db,
            download_id,
            state::BLOCKED,
            Some("Every file of this torrent was excluded by the security rules."),
        )
        .await?;
        return Ok(());
    }

    client.set_file_priority(hash, &check.excluded, 0).await?;
    client.start(hash).await?;
    downloads::set_state(&state.db, download_id, state::QUEUED, None).await?;
    Ok(())
}

#[tauri::command]
pub async fn downloads_list(state: State<'_, AppState>) -> CommandResult<Vec<Download>> {
    Ok(downloads::list(&state.db).await?)
}

#[tauri::command]
pub async fn downloads_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Vec<Download>> {
    Ok(downloads::list_for_game(&state.db, game_id).await?)
}

/// Stops following a download; optionally removes the torrent (and its files) from the client.
#[tauri::command]
pub async fn download_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
    remove_from_client: bool,
    delete_files: bool,
) -> CommandResult<()> {
    let download = downloads::get(&state.db, id).await?;
    // The cross-seeds of a download go with it.
    crate::crossseed::remove_for_download(&state, id).await;
    // Nothing would show a torrent left in the integrated client: it always leaves it.
    if (remove_from_client || download.integrated)
        && let Some(hash) = &download.client_hash
        && let Ok((_, client)) = state.client_of(&download).await
        && let Err(error) = client.remove(hash, delete_files).await
    {
        tracing::warn!(%error, "could not remove the torrent from the client");
    }
    downloads::delete(&state.db, id).await?;
    crate::protection::forget_password(&state, id);
    let game = games::get(&state.db, download.game_id).await?;
    let others = downloads::list_for_game(&state.db, game.id).await?;
    if others.is_empty() && matches!(game.status, GameStatus::Downloading | GameStatus::Error) {
        games::set_transfer_status(&state.db, game.id, GameStatus::Searching, None).await?;
        let _ = app.emit(events::LIBRARY_CHANGED, game.id);
    }
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());
    Ok(())
}

/// Deletes the torrent and the downloaded files of an installed game, shared by the
/// integrated client. The game itself is not touched, and the download stays listed.
#[tauri::command]
pub async fn download_delete_shared_files(
    app: AppHandle,
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<()> {
    let download = downloads::get(&state.db, id).await?;
    if !download.installed || !download.integrated {
        return Err(CommandError::new(
            "download.not_installed",
            "Only the files of an installed game can be deleted this way.",
        ));
    }
    if let Some(hash) = &download.client_hash {
        crate::crossseed::remove_for_download(&state, id).await;
        let (_, client) = state.client_of(&download).await?;
        client.remove(hash, true).await?;
    }
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());
    Ok(())
}

/// The files of a download, as its torrent client lists them.
#[tauri::command]
pub async fn download_files(
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<Vec<TorrentFile>> {
    let (client, hash) = torrent_of(&state, id).await?;
    Ok(client.files(&hash).await?)
}

/// The trackers of a download: their site only, the rest of an address holds the passkey.
#[tauri::command]
pub async fn download_trackers(state: State<'_, AppState>, id: i64) -> CommandResult<Vec<Tracker>> {
    let (client, hash) = torrent_of(&state, id).await?;
    Ok(client.trackers(&hash).await?)
}

async fn torrent_of(state: &AppState, id: i64) -> CommandResult<(Arc<dyn TorrentClient>, String)> {
    let download = downloads::get(&state.db, id).await?;
    let (_, client) = state.client_of(&download).await?;
    let hash = download.client_hash.ok_or(ClientError::Missing)?;
    Ok((client, hash))
}

/// The integrated client, for the Downloads page.
#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinOverview {
    running: bool,
    /// Port of incoming connections; none through a proxy.
    port: Option<u16>,
    proxy: bool,
    torrents: Vec<BuiltinView>,
}

/// The integrated client and its torrents, with what they are doing.
#[tauri::command]
pub async fn builtin_overview(state: State<'_, AppState>) -> CommandResult<BuiltinOverview> {
    match state.clients.running_builtin().await {
        Some(client) => Ok(BuiltinOverview {
            running: true,
            port: client.port(),
            proxy: client.config().engine.proxy.is_some(),
            torrents: client.views().await.map_err(ClientError::from)?,
        }),
        None => Ok(BuiltinOverview::default()),
    }
}

/// What the user can ask of a torrent of the integrated client.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuiltinAction {
    Pause,
    Resume,
    DownloadNow,
    Share,
    StopSharing,
}

#[tauri::command]
pub async fn builtin_action(
    app: AppHandle,
    state: State<'_, AppState>,
    info_hash: String,
    action: BuiltinAction,
) -> CommandResult<()> {
    let client = state.builtin().await?;
    let done = match action {
        BuiltinAction::Pause => client.pause(&info_hash).await,
        BuiltinAction::Resume => client.resume(&info_hash).await,
        BuiltinAction::DownloadNow => client.download_now(&info_hash).await,
        BuiltinAction::Share => client.set_sharing(&info_hash, true).await,
        BuiltinAction::StopSharing => client.set_sharing(&info_hash, false).await,
    };
    done.map_err(ClientError::from)?;
    if matches!(action, BuiltinAction::Resume | BuiltinAction::DownloadNow) {
        follow_again(&app, &state, &info_hash).await?;
    }
    client.tick().await.map_err(ClientError::from)?;
    // A download paused or resumed here is followed again by its state.
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());
    Ok(())
}

/// A download that failed is followed again once its torrent is resumed.
async fn follow_again(app: &AppHandle, state: &AppState, info_hash: &str) -> CommandResult<()> {
    for download in downloads::list(&state.db).await? {
        if download.client_hash.as_deref() != Some(info_hash)
            || download.state != state::ERROR
            || !download.integrated
        {
            continue;
        }
        downloads::set_state(&state.db, download.id, state::QUEUED, None).await?;
        games::set_transfer_status(&state.db, download.game_id, GameStatus::Downloading, None)
            .await?;
        let _ = app.emit(events::LIBRARY_CHANGED, download.game_id);
    }
    Ok(())
}

/// Closes the integrated client before an update replaces the application.
#[tauri::command]
pub async fn builtin_shutdown(state: State<'_, AppState>) -> CommandResult<()> {
    state.clients.stop_builtin().await;
    Ok(())
}

/// Checks the password of a password-protected download (archives extracted with it,
/// extracted files analysed) and keeps it for the test and the installation. Returns the
/// id of the static report of the extracted files.
#[tauri::command]
pub async fn downloads_unlock(app: AppHandle, id: i64, password: String) -> CommandResult<i64> {
    crate::protection::unlock(&app, id, password).await
}

/// Text of the note that gives the password of a protected download, if there is one.
#[tauri::command]
pub async fn downloads_password_note(
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<Option<String>> {
    crate::protection::note(&state, id).await
}
