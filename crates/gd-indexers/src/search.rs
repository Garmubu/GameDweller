//! Parallel search across every enabled indexer (Torznab feeds and catalog sites).

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::join_all;
use serde::Serialize;

use crate::backoff::Backoff;
use crate::cardigann::{self, CardigannIndexer};
use crate::error::IndexerError;
use crate::links::mask_secret;
use crate::torznab::{self, TorznabConfig, TorznabItem};

/// How an indexer is queried.
#[derive(Clone)]
pub enum Source {
    Torznab(TorznabConfig),
    /// A site of the catalog, with the categories to search.
    Cardigann {
        indexer: Arc<CardigannIndexer>,
        categories: Vec<i64>,
    },
}

/// An indexer to query.
#[derive(Clone)]
pub struct SearchTarget {
    pub indexer_id: i64,
    pub name: String,
    pub source: Source,
}

impl SearchTarget {
    /// Torznab target (convenience for tests and callers).
    pub fn torznab(indexer_id: i64, name: &str, config: TorznabConfig) -> Self {
        Self {
            indexer_id,
            name: name.to_owned(),
            source: Source::Torznab(config),
        }
    }
}

/// Converts a result of a catalog site to the common result type.
pub fn release_item(release: cardigann::Release) -> TorznabItem {
    let leechers = release.leechers();
    TorznabItem {
        title: release.title,
        guid: release.guid,
        link: release.download_url,
        magnet: release.magnet,
        size: release.size,
        seeders: release.seeders,
        leechers,
        info_hash: release.info_hash,
        published_at: release.published.map(|seconds| seconds * 1000),
        categories: release.categories,
    }
}

/// Outcome of the search on one indexer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerOutcome {
    pub indexer_id: i64,
    pub name: String,
    /// `ok`, `error`, `timeout` or `paused` (too many failures in a row).
    pub status: &'static str,
    pub error: Option<String>,
    /// Code of the error, for its translation.
    pub error_code: Option<String>,
    /// Variable part of the error (host, status...), shown in the translated message.
    pub error_detail: Option<String>,
    /// End of the pause of a paused indexer, Unix epoch milliseconds.
    pub paused_until: Option<i64>,
    pub count: usize,
    pub duration_ms: u64,
}

/// A result with the indexer that returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub indexer_id: i64,
    pub item: TorznabItem,
}

/// Search terms for a game title: the title without punctuation, then its main part
/// (before a subtitle) as a fallback.
pub fn search_queries(title: &str) -> Vec<String> {
    let clean = |text: &str| -> String {
        text.chars()
            .filter_map(|c| match c {
                '\'' | '’' | '®' | '™' | '©' => None,
                c if c.is_alphanumeric() => Some(c),
                _ => Some(' '),
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut queries = vec![clean(title)];
    let end = [":", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min();
    if let Some(end) = end {
        let main = clean(&title[..end]);
        if !main.is_empty() && !queries.contains(&main) {
            queries.push(main);
        }
    }
    queries.retain(|query| !query.is_empty());
    queries
}

async fn query_target(
    http: &reqwest::Client,
    target: &SearchTarget,
    query: &str,
    timeout: Duration,
) -> Result<Vec<TorznabItem>, IndexerError> {
    match &target.source {
        Source::Torznab(config) => torznab::search(http, config, query, timeout).await,
        Source::Cardigann {
            indexer,
            categories,
        } => indexer
            .search(&cardigann::Query {
                keywords: query.to_owned(),
                categories: categories.clone(),
            })
            .await
            .map(|releases| releases.into_iter().map(release_item).collect())
            .map_err(IndexerError::Cardigann),
    }
}

async fn search_one(
    http: &reqwest::Client,
    target: &SearchTarget,
    query: &str,
    timeout: Duration,
    backoff: &Backoff,
) -> (IndexerOutcome, Vec<Found>) {
    if let Some(status) = backoff.paused(target.indexer_id) {
        let outcome = IndexerOutcome {
            indexer_id: target.indexer_id,
            name: target.name.clone(),
            status: "paused",
            error: Some(status.last_error.clone()),
            error_code: Some("indexer.paused".to_owned()),
            error_detail: None,
            paused_until: status.paused_until,
            count: 0,
            duration_ms: 0,
        };
        return (outcome, Vec::new());
    }
    let started = Instant::now();
    let result = tokio::time::timeout(timeout, query_target(http, target, query, timeout)).await;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let api_key = match &target.source {
        Source::Torznab(config) => config.api_key.clone(),
        Source::Cardigann { .. } => None,
    };
    let (status, error, error_code, error_detail, items) = match result {
        Err(_) | Ok(Err(IndexerError::Timeout)) => (
            "timeout",
            None,
            Some("indexer.timeout".to_owned()),
            None,
            Vec::new(),
        ),
        Ok(Err(error)) => (
            "error",
            Some(mask_secret(&error.to_string(), api_key.as_deref())),
            Some(error.code().to_owned()),
            error
                .detail()
                .map(|detail| mask_secret(&detail, api_key.as_deref())),
            Vec::new(),
        ),
        Ok(Ok(items)) => ("ok", None, None, None, items),
    };
    match status {
        "ok" => backoff.ok(target.indexer_id),
        _ => {
            backoff.fail(target.indexer_id, error.as_deref().unwrap_or(status));
        }
    }
    let outcome = IndexerOutcome {
        indexer_id: target.indexer_id,
        name: target.name.clone(),
        status,
        error,
        error_code,
        error_detail,
        paused_until: None,
        count: items.len(),
        duration_ms,
    };
    let found = items
        .into_iter()
        .map(|item| Found {
            indexer_id: target.indexer_id,
            item,
        })
        .collect();
    (outcome, found)
}

/// Queries every target in parallel. An indexer that fails or times out does not prevent
/// the others from answering; paused indexers are skipped. When the first query returns
/// nothing at all, the following queries are tried.
pub async fn search_all(
    http: &reqwest::Client,
    targets: &[SearchTarget],
    queries: &[String],
    timeout: Duration,
    backoff: &Backoff,
) -> (Vec<Found>, Vec<IndexerOutcome>) {
    let mut last_outcomes = Vec::new();
    for query in queries {
        let answers = join_all(
            targets
                .iter()
                .map(|target| search_one(http, target, query, timeout, backoff)),
        )
        .await;
        let mut outcomes = Vec::with_capacity(answers.len());
        let mut found = Vec::new();
        for (outcome, items) in answers {
            outcomes.push(outcome);
            found.extend(items);
        }
        if !found.is_empty() {
            return (found, outcomes);
        }
        last_outcomes = outcomes;
    }
    (Vec::new(), last_outcomes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_from_titles() {
        assert_eq!(search_queries("Portal 2"), ["Portal 2"]);
        assert_eq!(
            search_queries("The Witcher® 3: Wild Hunt"),
            ["The Witcher 3 Wild Hunt", "The Witcher 3"]
        );
        assert_eq!(search_queries("Baldur's Gate 3"), ["Baldurs Gate 3"]);
        assert_eq!(
            search_queries("Star Wars - Knights of the Old Republic"),
            ["Star Wars Knights of the Old Republic", "Star Wars"]
        );
        assert!(search_queries("!!!").is_empty());
    }

    #[tokio::test]
    async fn unreachable_indexers_are_reported_without_failing() {
        let http = reqwest::Client::new();
        let targets = vec![SearchTarget::torznab(
            1,
            "Offline",
            TorznabConfig {
                // Port 9 (discard) on localhost: the connection is refused immediately.
                url: "http://127.0.0.1:9/api".into(),
                api_key: Some("secret-key".into()),
                categories: vec![4050],
            },
        )];
        let backoff = Backoff::new();
        let (found, outcomes) = search_all(
            &http,
            &targets,
            &["game".to_owned()],
            Duration::from_secs(5),
            &backoff,
        )
        .await;
        assert!(found.is_empty());
        assert_eq!(outcomes.len(), 1);
        assert_ne!(outcomes[0].status, "ok");
        assert!(
            !outcomes[0]
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("secret-key")
        );
        // after three failures in a row the indexer is skipped
        for _ in 0..2 {
            search_all(
                &http,
                &targets,
                &["game".to_owned()],
                Duration::from_secs(5),
                &backoff,
            )
            .await;
        }
        let (_, outcomes) = search_all(
            &http,
            &targets,
            &["game".to_owned()],
            Duration::from_secs(5),
            &backoff,
        )
        .await;
        assert_eq!(outcomes[0].status, "paused");
        assert!(outcomes[0].paused_until.is_some());
    }
}
