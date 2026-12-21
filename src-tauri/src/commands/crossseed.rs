use tauri::{AppHandle, State};

use crate::crossseed::{self, GameCrossSeed};
use crate::error::CommandResult;
use crate::state::AppState;

/// The cross-seeds of a game, and whether it can be searched.
#[tauri::command]
pub async fn cross_seed_of_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<GameCrossSeed> {
    crossseed::of_game(&state, game_id).await
}

/// Searches the completed downloads of a game on the ticked trackers. Returns how many.
#[tauri::command]
pub async fn cross_seed_search(app: AppHandle, game_id: i64) -> CommandResult<usize> {
    crossseed::search_game(&app, game_id).await
}

#[tauri::command]
pub async fn cross_seed_remove(state: State<'_, AppState>, info_hash: String) -> CommandResult<()> {
    crossseed::remove(&state, &info_hash).await
}

#[tauri::command]
pub async fn cross_seed_remove_all(state: State<'_, AppState>) -> CommandResult<usize> {
    crossseed::remove_all(&state).await
}

/// Number of cross-seeds, to offer their removal when the option is turned off.
#[tauri::command]
pub async fn cross_seed_count(state: State<'_, AppState>) -> CommandResult<usize> {
    Ok(gd_core::crossseed::list(&state.db).await?.len())
}
