//! Checks the release of the games added before their release: at startup, then every day.

use std::time::Duration;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::events;
use crate::state::AppState;

/// Leaves time for the interface to load and listen to the notifications.
const FIRST_CHECK: Duration = Duration::from_secs(20);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Starts the daily check.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            check_once(&app).await;
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

/// Rereads the release of the waiting games and announces those that came out. The search
/// is not started: the user chooses the release, which then goes through the analysis.
pub async fn check_once(app: &AppHandle) {
    let state = app.state::<AppState>();
    let language = state.metadata_language().await;
    let released = match state.metadata.check_releases(language).await {
        Ok(released) => released,
        Err(error) => {
            tracing::warn!(%error, "cannot check the releases");
            return;
        }
    };
    for game in released {
        tracing::info!(game = game.id, "game released");
        activity::record_quietly(
            &state.db,
            NewActivity::new(
                ActivityKind::GameReleased,
                format!("{} is released", game.title),
            )
            .game(game.id)
            .level(ActivityLevel::Success)
            .data(json!({ "title": game.title })),
        )
        .await;
        let _ = app.emit(
            events::GAME_RELEASED,
            json!({ "id": game.id, "title": game.title }),
        );
        let _ = app.emit(events::LIBRARY_CHANGED, game.id);
    }
}
