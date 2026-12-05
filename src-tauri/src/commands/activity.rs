use gd_core::activity::{self, ActivityEvent, ActivityFilter};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Activity events, most recent first.
#[tauri::command]
pub async fn activity_list(
    state: State<'_, AppState>,
    filter: ActivityFilter,
) -> CommandResult<Vec<ActivityEvent>> {
    Ok(activity::list(&state.db, &filter).await?)
}
