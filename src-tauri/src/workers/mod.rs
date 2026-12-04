//! Background tasks.

pub mod downloads;

use tauri::AppHandle;

/// Starts every background task.
pub fn start(app: &AppHandle) {
    downloads::spawn(app.clone());
}

/// Called once when a download finishes (hook for the post-download analysis).
pub fn on_download_completed(_app: &AppHandle, download_id: i64) {
    tracing::info!(download_id, "download completed");
}
