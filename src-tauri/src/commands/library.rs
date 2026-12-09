use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games::{self, Game, LibraryQuery};
use gd_metadata::GameSource;
use serde_json::json;
use tauri::{Emitter, State};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::removal::{RemovalOutcome, RemovalPreview};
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

/// What removing a game will delete from the computer (confirmation window).
#[tauri::command]
pub async fn library_remove_preview(
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<RemovalPreview> {
    crate::removal::preview(&state, id).await
}

/// Removes a game from the library and deletes it from the computer: installed game,
/// downloads with their torrents and files, work files and history. `confirmed_path`
/// repeats the installation folder when it is outside the games folder.
#[tauri::command]
pub async fn library_remove(
    state: State<'_, AppState>,
    id: i64,
    confirmed_path: Option<String>,
) -> CommandResult<RemovalOutcome> {
    crate::removal::remove(&state, id, confirmed_path).await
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

/// Starts the analysis of the games folder; `false` when one is already running.
#[tauri::command]
pub fn library_scan_start(app: tauri::AppHandle) -> bool {
    crate::scan::start(&app)
}

/// Report of the running or last analysis of the games folder.
#[tauri::command]
pub fn library_scan_report(state: State<'_, AppState>) -> crate::scan::ScanReport {
    state.scanner.report()
}

/// Associates a folder that the analysis did not recognise with a game chosen by the user.
#[tauri::command]
pub async fn library_associate_folder(
    state: State<'_, AppState>,
    path: String,
    source: GameSource,
    id: i64,
) -> CommandResult<Game> {
    let folder = std::path::PathBuf::from(&path);
    if !folder.is_dir() {
        return Err(CommandError::new(
            "library.folder_missing",
            format!("The folder {path} does not exist."),
        )
        .with_detail(Some(path)));
    }
    let language = state.metadata_language().await;
    crate::scan::link_folder(&state, &folder, source, id, language).await?;
    state.scanner.forget_unknown(&path);
    let installation = gd_core::installations::list(&state.db)
        .await?
        .into_iter()
        .find(|installation| installation.path == folder.display().to_string())
        .ok_or_else(|| CommandError::internal("the folder was not linked"))?;
    let game = games::get(&state.db, installation.game_id).await?;
    let _ = state.app.emit(events::LIBRARY_CHANGED, game.id);
    Ok(game)
}
