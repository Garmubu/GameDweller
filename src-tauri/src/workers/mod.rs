//! Background tasks.

pub mod downloads;
pub mod releases;
pub mod updates;

use tauri::AppHandle;

/// Starts every background task.
pub fn start(app: &AppHandle) {
    downloads::spawn(app.clone());
    releases::spawn(app.clone());
    updates::spawn(app.clone());
    crate::torrent::spawn_builtin(app.clone());
    crate::crossseed::spawn(app.clone());
}

/// Called once when a download finishes: starts the static analysis.
pub fn on_download_completed(app: &AppHandle, download_id: i64) {
    tracing::info!(
        download_id,
        "download completed, starting the static analysis"
    );
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::analysis::start_static_analysis(&handle, download_id).await {
            tracing::warn!(download_id, %error, "cannot start the static analysis");
        }
    });
}
