use std::time::Duration;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games::{self, GameStatus, ReleaseState};
use gd_core::indexers;
use gd_core::releases::{self, Release};
use gd_indexers::dlc::Dlc;
use gd_indexers::search::{self, IndexerOutcome};
use gd_metadata::{GameSource, MetadataLanguage};
use serde::Serialize;
use serde_json::json;
use tauri::{Emitter, State};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::searching::{self, Subject};
use crate::state::AppState;

/// Maximum time given to each indexer.
const INDEXER_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSearchResponse {
    pub query: String,
    pub releases: Vec<Release>,
    pub indexers: Vec<IndexerOutcome>,
}

/// Manual search of a game, or of one of its DLC: queries every enabled indexer and analyses
/// the results.
#[tauri::command]
pub async fn search_releases(
    state: State<'_, AppState>,
    game_id: i64,
    dlc_appid: Option<i64>,
) -> CommandResult<ReleaseSearchResponse> {
    let game = games::get(&state.db, game_id).await?;
    if game.release_state == Some(ReleaseState::Upcoming) {
        return Err(CommandError::new(
            "search.unreleased",
            "The game is not released yet: the search is available from its release.",
        ));
    }
    let enabled = indexers::list_enabled(&state.db).await?;
    if enabled.is_empty() {
        return Err(CommandError::new(
            "search.no_indexers",
            "No indexer is enabled. Add one in the Indexers tab.",
        ));
    }
    if game.release_state == Some(ReleaseState::Released) {
        games::set_release_state(&state.db, game_id, None).await?;
    }
    if game.status == GameStatus::Wanted {
        games::set_status(&state.db, game_id, GameStatus::Searching, None).await?;
        let _ = state.app.emit(events::LIBRARY_CHANGED, game_id);
    }

    let (targets, unavailable) = searching::targets(&state, &enabled).await;
    let dlc = match dlc_appid {
        Some(appid) => {
            let source = GameSource::Steam;
            let language = MetadataLanguage::English;
            let details = state.metadata.details(source, appid, language).await?;
            Some(Dlc {
                appid,
                title: details.title,
            })
        }
        None => None,
    };
    let queries = match &dlc {
        Some(dlc) => search::dlc_queries(&game.title, &dlc.title),
        None => search::search_queries(&game.title),
    };
    let query = queries
        .first()
        .and_then(|group| group.first())
        .cloned()
        .unwrap_or_default();
    // the user waits: the cross-seed searches let this one go first
    let _first = state.background.user_search();
    let ((found, mut outcomes), mut dlcs) = tokio::join!(
        search::search_all(
            &state.http,
            &targets,
            &queries,
            INDEXER_TIMEOUT,
            &state.backoff,
        ),
        searching::dlcs_of(&state, &game),
    );
    outcomes.extend(unavailable);

    let title = dlc
        .as_ref()
        .map_or_else(|| game.title.clone(), |dlc| dlc.title.clone());
    if let Some(dlc) = dlc
        && !dlcs.iter().any(|known| known.appid == dlc.appid)
    {
        dlcs.push(dlc);
    }
    let subject = Subject::read(&state, &game, dlcs).await?;
    let new_releases = searching::analyse(&state, &subject, &enabled, found).await?;
    let releases = releases::save_search_results(&state.db, game_id, &new_releases).await?;
    let failed = outcomes.iter().filter(|o| o.status != "ok").count();
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Search,
            format!("Search for {title}: {} results", releases.len()),
        )
        .game(game_id)
        .level(if failed > 0 && releases.is_empty() {
            ActivityLevel::Warning
        } else {
            ActivityLevel::Info
        })
        .data(json!({
            "title": title,
            "query": query,
            "count": releases.len(),
            "indexers": outcomes.len(),
            "failed": failed,
        })),
    )
    .await;

    Ok(ReleaseSearchResponse {
        query,
        releases,
        indexers: outcomes,
    })
}

/// Results of the previous searches of a game.
#[tauri::command]
pub async fn releases_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Vec<Release>> {
    Ok(releases::list_for_game(&state.db, game_id).await?)
}
