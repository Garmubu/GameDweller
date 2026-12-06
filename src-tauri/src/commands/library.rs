use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games::{self, Game, LibraryQuery};
use gd_metadata::GameSource;
use serde_json::json;
use tauri::{Emitter, State};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Adds a game found on the Discover page to the library.
#[tauri::command]
pub async fn library_add(
    state: State<'_, AppState>,
    source: GameSource,
    id: i64,
) -> CommandResult<Game> {
    let language = state.metadata_language().await;
    let details = state.metadata.details(source, id, language).await?;
    if !details.is_game {
        return Err(CommandError::new(
            "library.not_a_game",
            "This product is not a game: it cannot be added to the library.",
        ));
    }
    let game = games::insert(&state.db, &details.to_new_game()).await?;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::GameAdded,
            format!("{} added to the library", game.title),
        )
        .game(game.id)
        .level(ActivityLevel::Success)
        .data(json!({ "title": game.title })),
    )
    .await;
    let _ = state.app.emit(events::LIBRARY_CHANGED, game.id);
    Ok(game)
}

#[tauri::command]
pub async fn library_list(
    state: State<'_, AppState>,
    query: LibraryQuery,
) -> CommandResult<Vec<Game>> {
    Ok(games::list(&state.db, &query).await?)
}

#[tauri::command]
pub async fn library_get(state: State<'_, AppState>, id: i64) -> CommandResult<Game> {
    Ok(games::get(&state.db, id).await?)
}

#[tauri::command]
pub async fn library_genres(state: State<'_, AppState>) -> CommandResult<Vec<String>> {
    Ok(games::genres(&state.db).await?)
}

/// Removes a game from the library (downloaded and installed files are not touched).
#[tauri::command]
pub async fn library_remove(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    let game = games::get(&state.db, id).await?;
    games::delete(&state.db, id).await?;
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::GameRemoved,
            format!("{} removed from the library", game.title),
        )
        .data(json!({ "title": game.title })),
    )
    .await;
    let _ = state.app.emit(events::LIBRARY_CHANGED, id);
    Ok(())
}

/// Downloads the metadata of a game again (title, description, artwork…).
#[tauri::command]
pub async fn library_refresh_metadata(state: State<'_, AppState>, id: i64) -> CommandResult<Game> {
    let game = games::get(&state.db, id).await?;
    let language = state.metadata_language().await;
    let (source, source_id) = match (game.steam_appid, game.igdb_id) {
        (Some(appid), _) => (GameSource::Steam, appid),
        (None, Some(igdb_id)) => (GameSource::Igdb, igdb_id),
        (None, None) => return Ok(game),
    };
    let details = state.metadata.details(source, source_id, language).await?;
    let updated = games::update_metadata(&state.db, id, &details.to_new_game()).await?;
    let _ = state.app.emit(events::LIBRARY_CHANGED, id);
    Ok(updated)
}
