//! Follows the downloads in the torrent client.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use gd_clients::TransferState;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads::{self, Download, Progress, Swarm, state};
use gd_core::games::{self, GameStatus};
use gd_core::settings::map_local_path;
use gd_core::time::now_ms;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::CommandResult;
use crate::events;
use crate::state::AppState;

const ACTIVE_INTERVAL: Duration = Duration::from_secs(2);
const IDLE_INTERVAL: Duration = Duration::from_secs(10);
/// A torrent missing from the client right after being added is not reported immediately.
const MISSING_GRACE_MS: i64 = 60_000;

/// Starts the polling loop.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let delay = match poll_once(&app).await {
                Ok(active) if active > 0 => ACTIVE_INTERVAL,
                Ok(_) => IDLE_INTERVAL,
                Err(error) => {
                    tracing::debug!(%error, "download polling failed");
                    IDLE_INTERVAL
                }
            };
            tokio::time::sleep(delay).await;
        }
    });
}

fn state_of(transfer: TransferState) -> &'static str {
    match transfer {
        TransferState::Metadata => state::METADATA,
        TransferState::Queued => state::QUEUED,
        TransferState::Checking => state::CHECKING,
        TransferState::Downloading => state::DOWNLOADING,
        TransferState::Stalled => state::STALLED,
        TransferState::Paused => state::PAUSED,
        TransferState::Completed => state::COMPLETED,
        TransferState::Error => state::ERROR,
        TransferState::Unknown => state::QUEUED,
    }
}

async fn poll_once(app: &AppHandle) -> CommandResult<usize> {
    let state = app.state::<AppState>();
    let active = downloads::list_active(&state.db).await?;
    if active.is_empty() {
        return Ok(0);
    }
    // Each download is followed in the client it was given to.
    let mut groups: BTreeMap<Option<i64>, Vec<&Download>> = BTreeMap::new();
    for download in &active {
        groups.entry(download.client_id).or_default().push(download);
    }
    let mut statuses = Vec::new();
    let mut reached = HashSet::new();
    let mut failure = None;
    for (client_id, group) in &groups {
        let hashes: Vec<String> = group
            .iter()
            .filter_map(|download| download.client_hash.clone())
            .collect();
        let answer = match state.client_of(group[0]).await {
            Ok((_, client)) => client.statuses(&hashes).await.map_err(Into::into),
            Err(error) => Err(error),
        };
        match answer {
            Ok(found) => {
                statuses.extend(found);
                reached.insert(*client_id);
            }
            Err(error) => failure = Some(error),
        }
    }
    if reached.is_empty()
        && let Some(error) = failure
    {
        return Err(error);
    }
    let mappings = state.settings.read().await.path_mappings.clone();
    let now = now_ms();

    for download in &active {
        if !reached.contains(&download.client_id) {
            continue;
        }
        // The preparation task owns downloads until their transfer is started.
        if matches!(download.state.as_str(), state::PREPARING | state::METADATA) {
            continue;
        }
        let Some(hash) = &download.client_hash else {
            continue;
        };
        match statuses.iter().find(|status| &status.hash == hash) {
            None => {
                if now - download.created_at > MISSING_GRACE_MS {
                    downloads::set_state(
                        &state.db,
                        download.id,
                        state::MISSING,
                        Some("The torrent is no longer in the torrent client."),
                    )
                    .await?;
                }
            }
            Some(status) => {
                let new_state = state_of(status.state);
                // Paths of a client running on another machine.
                let save_path = map_local_path(&status.save_path, &mappings);
                let content_path = status
                    .content_path
                    .as_deref()
                    .map(|path| map_local_path(path, &mappings));
                downloads::update_progress(
                    &state.db,
                    download.id,
                    &Progress {
                        state: new_state,
                        progress: status.progress,
                        download_speed: status.download_speed,
                        eta_seconds: status.eta_seconds,
                        total_size: Some(status.size),
                        save_path: Some(save_path.as_str()),
                        content_path: content_path.as_deref(),
                        swarm: Swarm {
                            upload_speed: status.upload_speed,
                            ratio: status.ratio,
                            seeds: status.seeds,
                            peers: status.peers,
                            swarm_seeds: status.swarm_seeds,
                            swarm_peers: status.swarm_peers,
                        },
                    },
                )
                .await?;
                if new_state == state::COMPLETED {
                    on_completed(app, download).await;
                }
            }
        }
    }

    let all = downloads::list(&state.db).await?;
    let _ = app.emit(events::DOWNLOADS_CHANGED, &all);
    Ok(active.len())
}

/// The download finished: the game waits for the analysis.
async fn on_completed(app: &AppHandle, download: &Download) {
    let state = app.state::<AppState>();
    if let Err(error) =
        games::set_transfer_status(&state.db, download.game_id, GameStatus::ToAnalyze, None).await
    {
        tracing::warn!(%error, "cannot update the game status");
    }
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::DownloadCompleted,
            format!("{} downloaded", download.release_title),
        )
        .game(download.game_id)
        .level(ActivityLevel::Success)
        .data(json!({ "title": download.game_title, "release": download.release_title })),
    )
    .await;
    let _ = app.emit(events::LIBRARY_CHANGED, download.game_id);
    crate::workers::on_download_completed(app, download.id);
}
