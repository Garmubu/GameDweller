use std::path::PathBuf;

use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::download_clients;
use gd_core::folders::{FolderContext, check_games_folder};
use gd_core::installations;
use gd_core::settings::{self, AppSettings, PathMapping};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<AppSettings> {
    Ok(state.settings.read().await.clone())
}

/// Folders a games folder is compared with, on this computer.
pub(crate) async fn folder_context(
    state: &AppState,
    path_mappings: Vec<PathMapping>,
) -> CommandResult<FolderContext> {
    let downloads = download_clients::get_default(&state.db)
        .await?
        .and_then(|client| client.save_path);
    Ok(FolderContext::from_environment(
        Some(state.data_dir.clone()),
        downloads,
        path_mappings,
    ))
}

/// Checks a games folder (Settings › Games and the first-launch assistant).
#[tauri::command]
pub async fn folders_check(state: State<'_, AppState>, path: String) -> CommandResult<()> {
    let mappings = state.settings.read().await.path_mappings.clone();
    let context = folder_context(&state, mappings).await?;
    Ok(check_games_folder(&path, &context)?)
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> CommandResult<AppSettings> {
    let previous = state.settings.read().await.clone();
    let default_dir = crate::commands::app::default_library_dir(&state.app)?;
    let folder = |dir: &Option<String>| -> PathBuf {
        dir.as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| default_dir.clone())
    };
    let old_dir = folder(&previous.library_dir);
    let new_dir = folder(&settings.library_dir);
    let folder_changed = old_dir != new_dir;
    if folder_changed || previous.path_mappings != settings.path_mappings {
        let context = folder_context(&state, settings.path_mappings.clone()).await?;
        check_games_folder(&new_dir.display().to_string(), &context)?;
    }
    settings::save(&state.db, &settings).await?;
    *state.settings.write().await = settings.clone();
    if folder_changed {
        // The files are not moved: the paths follow the new folder, then the folder is read.
        let moved = installations::rebase_paths(
            &state.db,
            &old_dir.display().to_string(),
            &new_dir.display().to_string(),
        )
        .await?;
        tracing::info!(moved, "games folder changed");
        crate::scan::start(&state.app);
    }
    activity::record_quietly(
        &state.db,
        NewActivity::new(ActivityKind::SettingsChanged, "Settings updated"),
    )
    .await;
    Ok(settings)
}
