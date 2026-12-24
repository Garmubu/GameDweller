//! What the searches share: the indexers to query and the analysis of their results.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gd_core::games::Game;
use gd_core::indexers::Indexer;
use gd_core::protected_releases::{self, Protection};
use gd_core::releases::{self, NewRelease};
use gd_core::time::now_ms;
use gd_indexers::dlc::{Dlc, DlcContent, find_dlc};
use gd_indexers::links::redact_api_key;
use gd_indexers::magnet::magnet_info_hash;
use gd_indexers::search::{Found, IndexerOutcome, SearchTarget};
use gd_indexers::{LOW_RELEVANCE, ReleaseType, parse_release_name, release_relevance, year_of};
use gd_metadata::{DlcInfo, MetadataLanguage};
use gd_security::release_checks::{ReleaseFacts, median_size, release_risks};

use crate::error::CommandResult;
use crate::indexing;
use crate::state::AppState;

/// Relevance of the release of a DLC of the game: below the game itself, above the results
/// that are something else.
const DLC_RELEVANCE: f64 = 0.9;
/// Longest wait for the names of the DLC: the results are shown without them.
const DLC_NAMES_TIMEOUT: Duration = Duration::from_secs(20);

/// The game the results are compared with.
pub struct Subject {
    title: String,
    year: Option<i32>,
    /// DLC whose releases are recognised.
    dlcs: Vec<Dlc>,
    /// Usual size of the complete game, from the previous searches.
    size: Option<i64>,
}

impl Subject {
    pub async fn read(state: &AppState, game: &Game, dlcs: Vec<Dlc>) -> CommandResult<Self> {
        let sizes: Vec<i64> = releases::list_for_game(&state.db, game.id)
            .await?
            .iter()
            .filter(|release| {
                matches!(release.release_type.as_deref(), Some("full" | "repack"))
                    && release.dlc_appid().is_none()
                    && release
                        .relevance
                        .is_some_and(|score| score >= LOW_RELEVANCE)
            })
            .filter_map(|release| release.size)
            .collect();
        Ok(Self {
            title: game.title.clone(),
            year: game.release_date.as_deref().and_then(year_of),
            dlcs,
            size: median_size(&sizes),
        })
    }
}

fn named(dlcs: Vec<DlcInfo>) -> Vec<Dlc> {
    dlcs.into_iter()
        .filter(|dlc| !dlc.extra)
        .map(|dlc| Dlc {
            appid: dlc.appid,
            title: dlc.title,
        })
        .collect()
}

/// The DLC of a game, as its releases name them. None when Steam does not answer in time.
pub async fn dlcs_of(state: &AppState, game: &Game) -> Vec<Dlc> {
    let Some(appid) = game.steam_appid else {
        return Vec::new();
    };
    match tokio::time::timeout(
        DLC_NAMES_TIMEOUT,
        state.metadata.dlcs(appid, MetadataLanguage::English),
    )
    .await
    {
        Ok(Ok(dlcs)) => named(dlcs),
        Ok(Err(error)) => {
            tracing::warn!(%error, "the DLC of the game are not known");
            Vec::new()
        }
        Err(_) => {
            tracing::warn!("the DLC of the game are not known: Steam is too slow");
            Vec::new()
        }
    }
}

/// The DLC of a game already read by a search of the user, without any request.
pub async fn known_dlcs_of(state: &AppState, game: &Game) -> Vec<Dlc> {
    match game.steam_appid {
        Some(appid) => named(state.metadata.known_dlcs(appid).await),
        None => Vec::new(),
    }
}

/// The indexers as they are searched, and those that cannot be (a catalog site whose
/// definition cannot be read is reported, not fatal).
pub async fn targets(
    state: &AppState,
    indexers: &[Indexer],
) -> (Vec<SearchTarget>, Vec<IndexerOutcome>) {
    let mut targets = Vec::with_capacity(indexers.len());
    let mut unavailable = Vec::new();
    for indexer in indexers {
        match indexing::search_target(state, indexer).await {
            Ok(target) => targets.push(target),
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
    }
    (targets, unavailable)
}

/// Reads the name of every result: relevance, version, risks and protection. The links are
/// stored without the secrets of the indexers.
pub async fn analyse(
    state: &AppState,
    subject: &Subject,
    indexers: &[Indexer],
    found: Vec<Found>,
) -> CommandResult<Vec<NewRelease>> {
    let mut secrets = HashMap::new();
    for indexer in indexers.iter().filter(|indexer| indexer.is_cardigann()) {
        secrets.insert(indexer.id, indexing::secrets_of(state, indexer)?);
    }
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
        let score = release_relevance(&subject.title, subject.year, title_for_score, &item.title);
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
    for (_, item, parsed, score) in &mut analysed {
        let found = find_dlc(
            &subject.title,
            &subject.dlcs,
            parsed,
            &item.title,
            *score >= LOW_RELEVANCE,
            item.size,
            median.or(subject.size),
        );
        if let Some(found) = found {
            if found.content == DlcContent::Only {
                parsed.release_type = ReleaseType::DlcOnly;
            }
            *score = score.max(DLC_RELEVANCE);
            parsed.dlc = Some(found);
        }
    }
    let now = now_ms();
    // Releases already found protected (password note, encrypted archive).
    let known_protected = protected_releases::list(&state.db)
        .await
        .unwrap_or_default();

    Ok(analysed
        .into_iter()
        .map(|(indexer_id, item, parsed, score)| {
            let trusted = indexers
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
        .collect())
}
