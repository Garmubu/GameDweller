use gd_sandbox::NetworkMode;
use tauri::{AppHandle, State};

use crate::error::CommandResult;
use crate::state::AppState;
use crate::testing::{self, TestStatus};

/// Queues the isolated test of a completed download, optionally with the executable to
/// run (relative to the installation folder) and the way to block the network. Returns the
/// report id.
#[tauri::command]
pub async fn test_start(
    app: AppHandle,
    download_id: i64,
    executable: Option<String>,
    network: Option<NetworkMode>,
) -> CommandResult<i64> {
    testing::queue_test(&app, download_id, executable, network.unwrap_or_default()).await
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
