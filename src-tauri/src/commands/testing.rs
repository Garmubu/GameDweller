use tauri::{AppHandle, State};

use crate::error::CommandResult;
use crate::state::AppState;
use crate::testing::{self, TestStatus};

/// Queues the isolated test of a completed download. Returns the report id.
#[tauri::command]
pub async fn test_start(app: AppHandle, download_id: i64) -> CommandResult<i64> {
    testing::queue_test(&app, download_id).await
}

#[tauri::command]
pub async fn test_cancel(state: State<'_, AppState>, report_id: i64) -> CommandResult<bool> {
    Ok(state.tests.cancel(report_id))
}

/// Ends the test early: the game is stopped and the report is written with what was
/// observed. Returns `false` when the test is not installing or running the game.
#[tauri::command]
pub async fn test_finish_now(state: State<'_, AppState>, report_id: i64) -> CommandResult<bool> {
    Ok(state.tests.finish_now(report_id))
}

#[tauri::command]
pub async fn tests_status(state: State<'_, AppState>) -> CommandResult<Vec<TestStatus>> {
    Ok(state.tests.snapshot())
}
