use gd_core::components;
use tauri::{Emitter, State};

use crate::dlc::{self, GameDlcs};
use crate::error::CommandResult;
use crate::events;
use crate::state::AppState;

#[tauri::command]
pub async fn dlcs_for_game(state: State<'_, AppState>, game_id: i64) -> CommandResult<GameDlcs> {
    dlc::of_game(&state, game_id).await
}

/// Marks a DLC of an installed game as installed, or removes this mark.
#[tauri::command]
pub async fn dlc_set_installed(
    state: State<'_, AppState>,
    game_id: i64,
    appid: i64,
    title: String,
    installed: bool,
) -> CommandResult<()> {
    if installed {
        components::mark_dlc(&state.db, game_id, appid, &title).await?;
    } else {
        components::unmark_dlc(&state.db, game_id, appid).await?;
    }
    let _ = state.app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(())
}
