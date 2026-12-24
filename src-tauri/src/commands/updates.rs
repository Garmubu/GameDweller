use gd_core::updates::{self, GameUpdate, Watch};
use gd_core::version::GameVersion;
use gd_core::{indexers, installations};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::error::CommandResult;
use crate::events;
use crate::state::AppState;
use crate::updates::{UpdateCheck, UpdateStatus};

/// Updates of an installed game, shown on its page.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdates {
    #[serde(flatten)]
    pub watch: Watch,
    /// The installed version is known and can be compared.
    pub comparable: bool,
    /// The newest version first.
    pub updates: Vec<GameUpdate>,
}

/// What the automatic search represents.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesOverview {
    pub games: usize,
    pub indexers: usize,
    /// Requests sent each week, about.
    pub weekly_requests: usize,
}

/// Updates of a game; none when it is not installed.
#[tauri::command]
pub async fn updates_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Option<GameUpdates>> {
    let Some(installation) = installations::get_for_game(&state.db, game_id).await? else {
        return Ok(None);
    };
    Ok(Some(GameUpdates {
        watch: updates::watch(&state.db, game_id).await?,
        comparable: installation.game_version().is_comparable(),
        updates: updates::list(&state.db, game_id).await?,
    }))
}

/// Searches the updates of a game now.
#[tauri::command]
pub async fn updates_check(app: AppHandle, game_id: i64) -> CommandResult<UpdateCheck> {
    crate::updates::check_game(&app, game_id).await
}

/// Searches the updates of every watched game, at the pace of the automatic search. Returns
/// how many games were added to the queue.
#[tauri::command]
pub async fn updates_check_all(app: AppHandle, state: State<'_, AppState>) -> CommandResult<usize> {
    let games = updates::watched_games(&state.db).await?;
    let games = games.into_iter().map(|(id, _)| id).collect();
    Ok(crate::updates::enqueue(&app, games))
}

#[tauri::command]
pub async fn updates_status(state: State<'_, AppState>) -> CommandResult<UpdateStatus> {
    Ok(state.updates.status())
}

/// Leaves a version aside, or proposes it again.
#[tauri::command]
pub async fn updates_set_ignored(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: i64,
    version: Option<String>,
    build: Option<String>,
    ignored: bool,
) -> CommandResult<()> {
    let version = GameVersion::new(version, build);
    updates::set_ignored(&state.db, game_id, &version, ignored).await?;
    let _ = app.emit(events::LIBRARY_CHANGED, game_id);
    Ok(())
}

/// Searches the updates of a game, or no longer.
#[tauri::command]
pub async fn updates_set_watched(
    state: State<'_, AppState>,
    game_id: i64,
    watched: bool,
) -> CommandResult<()> {
    Ok(updates::set_watched(&state.db, game_id, watched).await?)
}

/// What the automatic search represents (Settings › Games).
#[tauri::command]
pub async fn updates_overview(state: State<'_, AppState>) -> CommandResult<UpdatesOverview> {
    let games = updates::watched_games(&state.db).await?.len();
    let indexers = indexers::list_enabled(&state.db).await?.len();
    Ok(UpdatesOverview {
        games,
        indexers,
        weekly_requests: games.min(updates::GAMES_PER_DAY * 7) * indexers,
    })
}
