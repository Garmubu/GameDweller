//! Parallel search across every enabled indexer.

use std::time::{Duration, Instant};

use futures::future::join_all;
use serde::Serialize;

use crate::error::IndexerError;
use crate::links::mask_secret;
use crate::torznab::{self, TorznabConfig, TorznabItem};

/// An indexer to query.
#[derive(Debug, Clone)]
pub struct SearchTarget {
    pub indexer_id: i64,
    pub name: String,
    pub config: TorznabConfig,
}

/// Outcome of the search on one indexer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerOutcome {
    pub indexer_id: i64,
    pub name: String,
    /// `ok`, `error` or `timeout`.
    pub status: &'static str,
    pub error: Option<String>,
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

async fn search_one(
    http: &reqwest::Client,
    target: &SearchTarget,
    query: &str,
    timeout: Duration,
) -> (IndexerOutcome, Vec<Found>) {
    let started = Instant::now();
    let result = tokio::time::timeout(
        timeout,
        torznab::search(http, &target.config, query, timeout),
    )
    .await;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (status, error, items) = match result {
        Err(_) | Ok(Err(IndexerError::Timeout)) => ("timeout", None, Vec::new()),
        Ok(Err(error)) => (
            "error",
            Some(mask_secret(
                &error.to_string(),
                target.config.api_key.as_deref(),
            )),
            Vec::new(),
        ),
        Ok(Ok(items)) => ("ok", None, items),
    };
    let outcome = IndexerOutcome {
        indexer_id: target.indexer_id,
        name: target.name.clone(),
        status,
        error,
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
/// the others from answering. When the first query returns nothing at all, the following
/// queries are tried.
pub async fn search_all(
    http: &reqwest::Client,
    targets: &[SearchTarget],
    queries: &[String],
    timeout: Duration,
) -> (Vec<Found>, Vec<IndexerOutcome>) {
    let mut last_outcomes = Vec::new();
    for query in queries {
        let answers = join_all(
            targets
                .iter()
                .map(|target| search_one(http, target, query, timeout)),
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
        let targets = vec![SearchTarget {
            indexer_id: 1,
            name: "Offline".into(),
            config: TorznabConfig {
                // Port 9 (discard) on localhost: the connection is refused immediately.
                url: "http://127.0.0.1:9/api".into(),
                api_key: Some("secret-key".into()),
                categories: vec![4050],
            },
        }];
        let (found, outcomes) = search_all(
            &http,
            &targets,
            &["game".to_owned()],
            Duration::from_secs(5),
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
    }
}
