//! Parallel search across every enabled indexer (Torznab feeds and catalog sites).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::join_all;
use gd_common::text::fold_accents;
use serde::Serialize;

use crate::backoff::Backoff;
use crate::cardigann::{self, CardigannIndexer};
use crate::dlc::own_words;
use crate::error::IndexerError;
use crate::links::mask_secret;
use crate::title::clean_title;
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

/// A title as the sites search it: without punctuation.
fn search_text(title: &str) -> String {
    title
        .chars()
        .filter_map(|c| match c {
            '\'' | '’' | '®' | '™' | '©' => None,
            // a combining accent belongs to the letter before it
            c if c.is_alphanumeric() || ('\u{0300}'..='\u{036F}').contains(&c) => Some(c),
            _ => Some(' '),
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Part of a title before its subtitle, when it has one.
fn main_title(title: &str) -> Option<&str> {
    let end = [":", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()?;
    Some(&title[..end])
}

/// Groups of search terms, tried one after the other: each holds a title without accents,
/// then as written when they differ. Release names rarely have accents and many sites do not
/// find `Pokemon` with `Pokémon`, while some index the accented names.
fn query_groups(titles: impl IntoIterator<Item = String>) -> Vec<Vec<String>> {
    let mut seen = HashSet::new();
    titles
        .into_iter()
        .map(|title| {
            [fold_accents(&title), title]
                .into_iter()
                .filter(|query| !query.is_empty() && seen.insert(query.to_lowercase()))
                .collect::<Vec<_>>()
        })
        .filter(|group| !group.is_empty())
        .collect()
}

/// Search terms for a game title: the title without punctuation, then its main part (before
/// a subtitle) as a fallback.
pub fn search_queries(title: &str) -> Vec<Vec<String>> {
    query_groups(
        std::iter::once(title)
            .chain(main_title(title))
            .map(search_text),
    )
}

/// Search terms for a DLC: its name with the one of the game, then with the main title of the
/// game only.
pub fn dlc_queries(game_title: &str, dlc_title: &str) -> Vec<Vec<String>> {
    let name = search_text(dlc_title);
    let game = search_text(main_title(game_title).unwrap_or(game_title));
    let own = own_words(game_title, dlc_title).map(|words| words.join(" "));
    let is_complete = name.to_lowercase().starts_with(&game.to_lowercase());
    query_groups(
        [
            Some(if is_complete {
                name
            } else {
                format!("{game} {name}")
            }),
            own.map(|own| format!("{game} {own}")),
        ]
        .into_iter()
        .flatten(),
    )
}

async fn query_target(
    http: &reqwest::Client,
    target: &SearchTarget,
    query: &str,
    timeout: Duration,
) -> Result<Vec<TorznabItem>, IndexerError> {
    let mut items: Vec<TorznabItem> = match &target.source {
        Source::Torznab(config) => torznab::search(http, config, query, timeout).await?,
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
            .map_err(IndexerError::Cardigann)?,
    };
    for item in &mut items {
        item.title = clean_title(&item.title);
    }
    Ok(items)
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

/// Searches one indexer for every term of a group, one after the other, and merges the
/// results. Stops at the first term the indexer does not answer.
async fn search_group(
    http: &reqwest::Client,
    target: &SearchTarget,
    group: &[String],
    timeout: Duration,
    backoff: &Backoff,
) -> Option<(IndexerOutcome, Vec<Found>)> {
    let (first, others) = group.split_first()?;
    let (mut outcome, mut found) = search_one(http, target, first, timeout, backoff).await;
    let mut seen: HashSet<String> = found.iter().map(|f| f.item.guid.clone()).collect();
    for query in others {
        if outcome.status != "ok" {
            break;
        }
        let (next, items) = search_one(http, target, query, timeout, backoff).await;
        outcome.duration_ms = outcome.duration_ms.saturating_add(next.duration_ms);
        // the results already received are kept when a later term fails
        if next.status != "ok" {
            break;
        }
        found.extend(
            items
                .into_iter()
                .filter(|f| seen.insert(f.item.guid.clone())),
        );
    }
    outcome.count = found.len();
    Some((outcome, found))
}

/// Queries every target in parallel. An indexer that fails or times out does not prevent
/// the others from answering; paused indexers are skipped. When a group of terms returns
/// nothing at all, the following group is tried.
pub async fn search_all(
    http: &reqwest::Client,
    targets: &[SearchTarget],
    queries: &[Vec<String>],
    timeout: Duration,
    backoff: &Backoff,
) -> (Vec<Found>, Vec<IndexerOutcome>) {
    let mut last_outcomes = Vec::new();
    for group in queries {
        let answers = join_all(
            targets
                .iter()
                .map(|target| search_group(http, target, group, timeout, backoff)),
        )
        .await;
        let mut outcomes = Vec::with_capacity(answers.len());
        let mut found = Vec::new();
        for (outcome, items) in answers.into_iter().flatten() {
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

    fn flat(title: &str) -> Vec<String> {
        search_queries(title).concat()
    }

    fn torznab_target(indexer_id: i64, name: &str, config: TorznabConfig) -> SearchTarget {
        SearchTarget {
            indexer_id,
            name: name.to_owned(),
            source: Source::Torznab(config),
        }
    }

    #[test]
    fn queries_of_a_dlc_name_its_game() {
        assert_eq!(
            dlc_queries("ELDEN RING", "ELDEN RING Shadow of the Erdtree"),
            [
                ["ELDEN RING Shadow of the Erdtree"],
                ["ELDEN RING shadow of erdtree"],
            ]
        );
        assert_eq!(
            dlc_queries(
                "The Witcher 3: Wild Hunt",
                "The Witcher 3: Wild Hunt - Blood and Wine",
            ),
            [
                ["The Witcher 3 Wild Hunt Blood and Wine"],
                ["The Witcher 3 blood and wine"],
            ]
        );
        assert_eq!(dlc_queries("Hades", "Season Pass"), [["Hades Season Pass"]]);
    }

    #[test]
    fn queries_from_titles() {
        assert_eq!(flat("Portal 2"), ["Portal 2"]);
        assert_eq!(
            flat("The Witcher® 3: Wild Hunt"),
            ["The Witcher 3 Wild Hunt", "The Witcher 3"]
        );
        assert_eq!(flat("Baldur's Gate 3"), ["Baldurs Gate 3"]);
        assert_eq!(
            flat("Star Wars - Knights of the Old Republic"),
            ["Star Wars Knights of the Old Republic", "Star Wars"]
        );
        assert!(flat("!!!").is_empty());
    }

    #[test]
    fn accented_titles_are_searched_without_accents_first() {
        assert_eq!(
            search_queries("Pokémon Écarlate"),
            [["Pokemon Ecarlate", "Pokémon Écarlate"]]
        );
        assert_eq!(
            search_queries("Pokémon: Édition"),
            [
                ["Pokemon Edition", "Pokémon Édition"],
                ["Pokemon", "Pokémon"]
            ]
        );
    }

    #[tokio::test]
    async fn both_spellings_are_sent_and_titles_repaired() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/api", listener.local_addr().unwrap());
        let (sender, mut requests) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 4096];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                sender.send(request).ok();
                let body = "<rss><channel><item><title>Pok&amp;eacute;mon</title>\
                    <guid>1</guid></item></channel></rss>";
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(answer.as_bytes()).await.ok();
            }
        });
        let targets = vec![torznab_target(
            1,
            "Fake",
            TorznabConfig {
                url,
                api_key: None,
                categories: vec![4050],
            },
        )];
        let (found, outcomes) = search_all(
            &reqwest::Client::new(),
            &targets,
            &search_queries("Pokémon"),
            Duration::from_secs(5),
            &Backoff::new(),
        )
        .await;
        assert!(requests.recv().await.unwrap().contains("q=Pokemon&"));
        assert!(requests.recv().await.unwrap().contains("q=Pok%C3%A9mon&"));
        assert!(requests.try_recv().is_err());
        // the same result from both requests is kept once
        assert_eq!(found.len(), 1);
        assert_eq!(outcomes[0].count, 1);
        assert_eq!(found[0].item.title, "Pokémon");
    }

    #[tokio::test]
    async fn unreachable_indexers_are_reported_without_failing() {
        let http = reqwest::Client::new();
        let targets = vec![torznab_target(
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
            &[vec!["game".to_owned()]],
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
                &[vec!["game".to_owned()]],
                Duration::from_secs(5),
                &backoff,
            )
            .await;
        }
        let (_, outcomes) = search_all(
            &http,
            &targets,
            &[vec!["game".to_owned()]],
            Duration::from_secs(5),
            &backoff,
        )
        .await;
        assert_eq!(outcomes[0].status, "paused");
        assert!(outcomes[0].paused_until.is_some());
    }
}
