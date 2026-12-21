use std::collections::HashSet;
use std::time::Duration;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::games::{self, GameStatus, ReleaseState};
use gd_core::indexers;
use gd_core::protected_releases::{self, Protection};
use gd_core::releases::{self, NewRelease, Release};
use gd_core::time::now_ms;
use gd_indexers::links::redact_api_key;
use gd_indexers::search::{self, IndexerOutcome, SearchTarget};
use gd_indexers::{LOW_RELEVANCE, ReleaseType, parse_release_name, release_relevance, year_of};
use gd_security::release_checks::{ReleaseFacts, median_size, release_risks};
use serde::Serialize;
use serde_json::json;
use tauri::{Emitter, State};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::indexing;
use crate::state::AppState;

/// Maximum time given to each indexer.
const INDEXER_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSearchResponse {
    pub query: String,
    pub releases: Vec<Release>,
    pub indexers: Vec<IndexerOutcome>,
}

/// Extracts the hexadecimal info hash of a magnet link (hexadecimal or base32 form).
pub fn magnet_info_hash(magnet: &str) -> Option<String> {
    let start = magnet.to_ascii_lowercase().find("xt=urn:btih:")? + "xt=urn:btih:".len();
    let hash: String = magnet[start..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(hash.to_ascii_lowercase());
    }
    if hash.len() == 32 {
        return base32_to_hex(&hash);
    }
    None
}

/// Decodes a 32-character RFC 4648 base32 info hash to hexadecimal.
fn base32_to_hex(value: &str) -> Option<String> {
    let mut bits: u64 = 0;
    let mut bit_count = 0u32;
    let mut bytes = Vec::with_capacity(20);
    for c in value.chars() {
        let digit = match c.to_ascii_uppercase() {
            letter @ 'A'..='Z' => u64::from(letter as u8 - b'A'),
            number @ '2'..='7' => u64::from(number as u8 - b'2') + 26,
            _ => return None,
        };
        bits = (bits << 5) | digit;
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            bytes.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    (bytes.len() == 20).then(|| bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Manual search: queries every enabled indexer and analyses the results.
#[tauri::command]
pub async fn search_releases(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<ReleaseSearchResponse> {
    let game = games::get(&state.db, game_id).await?;
    if game.release_state == Some(ReleaseState::Upcoming) {
        return Err(CommandError::new(
            "search.unreleased",
            "The game is not released yet: the search is available from its release.",
        ));
    }
    let enabled = indexers::list_enabled(&state.db).await?;
    if enabled.is_empty() {
        return Err(CommandError::new(
            "search.no_indexers",
            "No indexer is enabled. Add one in the Indexers tab.",
        ));
    }
    if game.release_state == Some(ReleaseState::Released) {
        games::set_release_state(&state.db, game_id, None).await?;
    }
    if game.status == GameStatus::Wanted {
        games::set_status(&state.db, game_id, GameStatus::Searching, None).await?;
        let _ = state.app.emit(events::LIBRARY_CHANGED, game_id);
    }

    let mut targets: Vec<SearchTarget> = Vec::with_capacity(enabled.len());
    let mut unavailable = Vec::new();
    let mut secrets = std::collections::HashMap::new();
    for indexer in &enabled {
        match indexing::search_target(&state, indexer).await {
            Ok(target) => targets.push(target),
            // a catalog site whose definition cannot be read is reported, not fatal
            Err(error) => unavailable.push(IndexerOutcome {
                indexer_id: indexer.id,
                name: indexer.name.clone(),
                status: "error",
                error: Some(error.message.clone()),
                error_code: Some(error.code.clone()),
                error_detail: error.detail.clone(),
                paused_until: None,
                count: 0,
                duration_ms: 0,
            }),
        }
        if indexer.is_cardigann() {
            secrets.insert(indexer.id, indexing::secrets_of(&state, indexer)?);
        }
    }
    let queries = search::search_queries(&game.title);
    let query = queries
        .first()
        .and_then(|group| group.first())
        .cloned()
        .unwrap_or_default();
    // the user waits: the cross-seed searches let this one go first
    let _first = state.cross_seeding.user_search();
    let (found, mut outcomes) = search::search_all(
        &state.http,
        &targets,
        &queries,
        INDEXER_TIMEOUT,
        &state.backoff,
    )
    .await;
    outcomes.extend(unavailable);

    // Analyse every result.
    let game_year = game.release_date.as_deref().and_then(year_of);
    let mut seen = HashSet::new();
    let mut analysed = Vec::new();
    for result in found {
        let item = result.item;
        if !seen.insert(item.guid.clone()) {
            continue;
        }
        let parsed = parse_release_name(&item.title);
        let title_for_score = if parsed.title.is_empty() {
            item.title.as_str()
        } else {
            parsed.title.as_str()
        };
        let score = release_relevance(&game.title, game_year, title_for_score, &item.title);
        analysed.push((result.indexer_id, item, parsed, score));
    }

    let full_game_sizes: Vec<i64> = analysed
        .iter()
        .filter(|(_, _, parsed, score)| {
            *score >= LOW_RELEVANCE
                && matches!(parsed.release_type, ReleaseType::Full | ReleaseType::Repack)
        })
        .filter_map(|(_, item, _, _)| item.size)
        .collect();
    let median = median_size(&full_game_sizes);
    let now = now_ms();
    // Releases already found protected (password note, encrypted archive).
    let known_protected = protected_releases::list(&state.db)
        .await
        .unwrap_or_default();

    let new_releases: Vec<NewRelease> = analysed
        .into_iter()
        .map(|(indexer_id, item, parsed, score)| {
            let trusted = enabled
                .iter()
                .any(|indexer| indexer.id == indexer_id && indexer.trusted);
            let facts = ReleaseFacts {
                size: item.size,
                seeders: item.seeders,
                published_at: item.published_at,
                indexer_trusted: trusted,
                full_game: matches!(parsed.release_type, ReleaseType::Full | ReleaseType::Repack),
            };
            let risks = release_risks(&facts, median, now);
            let info_hash = item
                .info_hash
                .clone()
                .or_else(|| item.magnet.as_deref().and_then(magnet_info_hash));
            let protection = protected_releases::protection_of(
                &known_protected,
                info_hash.as_deref(),
                &item.title,
                Some(indexer_id),
            )
            .or(parsed.password_protected.then_some(Protection::Probable))
            .map(|protection| protection.as_str().to_owned());
            NewRelease {
                indexer_id: Some(indexer_id),
                guid: item.guid.clone(),
                title: item.title.clone(),
                size: item.size,
                seeders: item.seeders,
                leechers: item.leechers,
                info_hash,
                // secrets (API keys, passkeys) never reach the database
                link: item.link.as_deref().map(|link| {
                    let link = redact_api_key(link);
                    match secrets.get(&indexer_id) {
                        Some(values) => indexing::redact_secrets(&link, values),
                        None => link,
                    }
                }),
                magnet: item.magnet.clone(),
                published_at: item.published_at,
                version: parsed.version.clone(),
                languages: parsed.languages.clone(),
                release_type: Some(parsed.release_type.as_str().to_owned()),
                release_group: parsed.group.clone(),
                parsed: serde_json::to_value(&parsed).unwrap_or_default(),
                risk_flags: serde_json::to_value(&risks).unwrap_or_default(),
                relevance: Some((score * 100.0).round() / 100.0),
                protection,
            }
        })
        .collect();

    let releases = releases::save_search_results(&state.db, game_id, &new_releases).await?;
    let failed = outcomes.iter().filter(|o| o.status != "ok").count();
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::Search,
            format!("Search for {}: {} results", game.title, releases.len()),
        )
        .game(game_id)
        .level(if failed > 0 && releases.is_empty() {
            ActivityLevel::Warning
        } else {
            ActivityLevel::Info
        })
        .data(json!({
            "title": game.title,
            "query": query,
            "count": releases.len(),
            "indexers": outcomes.len(),
            "failed": failed,
        })),
    )
    .await;

    Ok(ReleaseSearchResponse {
        query,
        releases,
        indexers: outcomes,
    })
}

/// Results of the previous searches of a game.
#[tauri::command]
pub async fn releases_for_game(
    state: State<'_, AppState>,
    game_id: i64,
) -> CommandResult<Vec<Release>> {
    Ok(releases::list_for_game(&state.db, game_id).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_magnet_hashes() {
        assert_eq!(
            magnet_info_hash(
                "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=Game"
            )
            .as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(magnet_info_hash("magnet:?xt=urn:btih:SHORT"), None);
        // Base32 form of 0123456789abcdef0123456789abcdef01234567.
        assert_eq!(
            magnet_info_hash("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(magnet_info_hash("https://example.org"), None);
    }
}
