//! Searches made without the user waiting: cross-seed and updates of the games. They follow
//! one pace for all, let the searches of the user go first, and respect the pauses of the
//! indexers.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gd_common::sync::lock;
use gd_core::pace::Limiter;
use gd_indexers::search::{self, Found, SearchTarget};

use crate::state::AppState;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Default)]
pub struct BackgroundSearches {
    limiter: Mutex<Limiter>,
    /// Searches the user is waiting for.
    user_searches: AtomicUsize,
}

impl BackgroundSearches {
    /// To hold while the user waits for a search.
    pub fn user_search(&self) -> UserSearch<'_> {
        self.user_searches.fetch_add(1, Ordering::SeqCst);
        UserSearch(&self.user_searches)
    }
}

pub struct UserSearch<'a>(&'a AtomicUsize);

impl Drop for UserSearch<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits for the turn of the next request to an indexer, after the searches of the user.
pub async fn wait_turn(state: &AppState, indexer_id: i64) {
    while state.background.user_searches.load(Ordering::SeqCst) > 0 {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let wait = lock(&state.background.limiter).book(indexer_id, Instant::now());
    tokio::time::sleep(wait).await;
}

/// The releases of one indexer, trying the next wording when nothing is found. `None` when
/// the indexer did not answer (error or pause).
pub async fn search_indexer(
    state: &AppState,
    target: &SearchTarget,
    queries: &[Vec<String>],
) -> Option<Vec<Found>> {
    for group in queries {
        wait_turn(state, target.indexer_id).await;
        let (found, outcomes) = search::search_all(
            &state.http,
            std::slice::from_ref(target),
            std::slice::from_ref(group),
            SEARCH_TIMEOUT,
            &state.backoff,
        )
        .await;
        if !found.is_empty() {
            return Some(found);
        }
        if outcomes.iter().any(|outcome| outcome.status != "ok") {
            return None;
        }
    }
    Some(Vec::new())
}
