use gd_core::security_reports::{self, SecurityReport};
use tauri::{AppHandle, State};

use crate::analysis;
use crate::error::CommandResult;
use crate::state::AppState;

/// Runs the static analysis of a download again. Returns the new report id.
#[tauri::command]
pub async fn analysis_static_run(app: AppHandle, download_id: i64) -> CommandResult<i64> {
    analysis::start_static_analysis(&app, download_id).await
}

#[tauri::command]
pub async fn security_reports_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Vec<SecurityReport>> {
    Ok(security_reports::list_for_game(&state.db, game_id).await?)
}

#[tauri::command]
pub async fn security_report_get(
    state: State<'_, AppState>,
    id: i64,
) -> CommandResult<SecurityReport> {
    Ok(security_reports::get(&state.db, id).await?)
}
