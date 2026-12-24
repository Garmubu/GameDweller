use gd_install::prerequisites::{Installed, Prerequisite};
use tauri::{AppHandle, State};

use crate::error::CommandResult;
use crate::prerequisites::{self, GameRequirements, PrerequisiteProgress};
use crate::state::AppState;

#[tauri::command]
pub async fn prerequisites_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<GameRequirements> {
    prerequisites::of_game(&state, game_id).await
}

/// The installation in progress, if any.
#[tauri::command]
pub fn prerequisites_progress(state: State<'_, AppState>) -> Option<PrerequisiteProgress> {
    state.prerequisites.snapshot()
}

/// Installs a component of Windows from the site of Microsoft.
#[tauri::command]
pub async fn prerequisite_install(
    app: AppHandle,
    prerequisite: Prerequisite,
) -> CommandResult<Installed> {
    prerequisites::install(&app, prerequisite).await
}
