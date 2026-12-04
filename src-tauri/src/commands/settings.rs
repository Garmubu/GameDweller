use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::settings::{self, AppSettings};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<AppSettings> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> CommandResult<AppSettings> {
    settings::save(&state.db, &settings).await?;
    *state.settings.write().await = settings.clone();
    activity::record_quietly(
        &state.db,
        NewActivity::new(ActivityKind::SettingsChanged, "Settings updated"),
    )
    .await;
    Ok(settings)
}
