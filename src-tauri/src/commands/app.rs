use serde::Serialize;
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub data_dir: String,
    pub log_dir: String,
    pub default_library_dir: String,
}

/// Default root folder of game installations: `%USERPROFILE%\Games\GameDweller`.
pub fn default_library_dir(app: &tauri::AppHandle) -> CommandResult<std::path::PathBuf> {
    Ok(app.path().home_dir()?.join("Games").join("GameDweller"))
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> CommandResult<AppInfo> {
    let package = state.app.package_info();
    Ok(AppInfo {
        name: package.name.clone(),
        version: package.version.to_string(),
        data_dir: state.data_dir.display().to_string(),
        log_dir: state.log_dir.display().to_string(),
        default_library_dir: default_library_dir(&state.app)?.display().to_string(),
    })
}

/// Opens the folder containing the log files in the Windows file explorer.
#[tauri::command]
pub async fn open_log_folder(state: State<'_, AppState>) -> CommandResult<()> {
    state
        .app
        .opener()
        .open_path(state.log_dir.display().to_string(), None::<&str>)
        .map_err(|e| CommandError::new("app.open_failed", e.to_string()))
}
