use gd_metadata::{DlcInfo, FeaturedResponse, GameDetails, GameSource, SearchResponse};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Instant search used by the Discover page.
#[tauri::command]
pub async fn discover_search(
    state: State<'_, AppState>,
    query: String,
) -> CommandResult<SearchResponse> {
    let language = state.metadata_language().await;
    let sexual = state.sexual_content().await;
    Ok(state.metadata.search(&query, language, sexual).await?)
}

/// Games of a publisher or a studio.
#[tauri::command]
pub async fn discover_company(
    state: State<'_, AppState>,
    query: String,
) -> CommandResult<SearchResponse> {
    let language = state.metadata_language().await;
    let sexual = state.sexual_content().await;
    Ok(state
        .metadata
        .search_company(&query, language, sexual)
        .await?)
}

/// Highlights (new releases, top sellers, specials, coming soon).
#[tauri::command]
pub async fn discover_featured(state: State<'_, AppState>) -> CommandResult<FeaturedResponse> {
    let language = state.metadata_language().await;
    let sexual = state.sexual_content().await;
    Ok(state.metadata.featured(language, sexual).await?)
}

#[tauri::command]
pub async fn game_details(
    state: State<'_, AppState>,
    source: GameSource,
    id: i64,
) -> CommandResult<GameDetails> {
    let language = state.metadata_language().await;
    Ok(state.metadata.details(source, id, language).await?)
}

#[tauri::command]
pub async fn game_dlcs(state: State<'_, AppState>, appid: i64) -> CommandResult<Vec<DlcInfo>> {
    let language = state.metadata_language().await;
    Ok(state.metadata.dlcs(appid, language).await?)
}
