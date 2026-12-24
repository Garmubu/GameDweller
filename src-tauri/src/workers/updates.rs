//! Search of the updates of the installed games: a few minutes after the start, then every
//! day. Each game is searched once a week, and 20 games a day at most.

use std::time::Duration;

use gd_core::time::now_ms;
use gd_core::updates;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Leaves the start to the interface and to the user.
const FIRST_CHECK: Duration = Duration::from_secs(3 * 60);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            check_due(&app).await;
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

/// Searches the games that were not for a week, unless the setting is off.
async fn check_due(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.settings.read().await.check_game_updates {
        return;
    }
    match updates::watched_games(&state.db).await {
        Ok(games) => {
            crate::updates::enqueue(app, updates::due(&games, now_ms()));
        }
        Err(error) => tracing::warn!(%error, "cannot list the games to update"),
    }
}
