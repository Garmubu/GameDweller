//! Cross-seed: a game already downloaded is also shared on other trackers, from the files
//! already there. This holds the strict comparison of two torrents, the pace of the requests
//! to the trackers, and the records of what was added and searched. Ported from cinearr; the
//! idea is that of cross-seed (github.com/cross-seed/cross-seed, Apache-2.0), without its
//! code: only torrents with exactly the same files are shared, never a partial match.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::db::Database;
use crate::error::CoreResult;
use crate::time::now_ms;

/// Pause between two requests of the cross-seed to the same indexer.
pub const REQUEST_SPACING: Duration = Duration::from_secs(10);
/// A torrent is not searched again on an indexer before this long, except when asked.
pub const SEARCH_AGAIN_MS: i64 = 30 * 24 * 3600 * 1000;
/// Downloads of the past searched each day, at most.
pub const BACKFILL_PER_DAY: usize = 50;

/// A file of a torrent: its path in the download folder, the name of the torrent first, with
/// `/` separators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedFile {
    pub path: String,
    pub size: i64,
}

/// Whether a path is a padding file (BEP 47, or the older names of BitComet).
fn is_padding(path: &str) -> bool {
    path.split('/')
        .any(|segment| segment == ".pad" || segment.starts_with("_____padding_file"))
}

/// The files of a torrent without its root.
struct Split {
    /// Folder of the torrent, or its single file.
    root: String,
    folder: bool,
    /// Paths under the root, with their size, sorted.
    files: Vec<(String, i64)>,
}

/// `None` when the files do not share one root.
fn split(files: &[SharedFile]) -> Option<Split> {
    let mut split: Option<Split> = None;
    for file in files {
        let path = file.path.replace('\\', "/");
        let path = path.trim_matches('/');
        if path.is_empty() || is_padding(path) {
            continue;
        }
        let (root, rest, folder) = match path.split_once('/') {
            Some((root, rest)) => (root, rest, true),
            None => (path, "", false),
        };
        let split = split.get_or_insert_with(|| Split {
            root: root.to_owned(),
            folder,
            files: Vec::new(),
        });
        if split.root != root || split.folder != folder {
            return None;
        }
        split.files.push((rest.to_owned(), file.size));
    }
    if let Some(split) = &mut split {
        split.files.sort();
    }
    split
}

/// A candidate that can be tried: the client still checks every piece before sharing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Name of the candidate (its folder, or its single file).
    pub root: String,
    /// That of the files on the disk.
    pub source_root: String,
}

impl Match {
    /// The candidate expects other names: the files are shared through hard links.
    pub fn renamed(&self) -> bool {
        self.root != self.source_root
    }
}

/// Compares a candidate with the files of the source: the same number of files, of the same
/// sizes, at the same paths; only the name of the torrent may differ. Padding files are left
/// out on both sides. The error says why the candidate is refused.
pub fn compare(source: &[SharedFile], candidate: &[SharedFile]) -> Result<Match, String> {
    let (Some(source), Some(candidate)) = (split(source), split(candidate)) else {
        return Err("no usable file list".into());
    };
    if source.folder != candidate.folder {
        return Err("one torrent is a folder, the other a single file".into());
    }
    if source.files.len() != candidate.files.len() {
        return Err("different number of files".into());
    }
    if let Some((path, _)) = candidate
        .files
        .iter()
        .zip(&source.files)
        .find(|(theirs, ours)| theirs != ours)
        .map(|(theirs, _)| theirs)
    {
        return Err(format!("different files: {path}"));
    }
    Ok(Match {
        root: candidate.root,
        source_root: source.root,
    })
}

/// Total size of the files of a torrent, padding left out.
pub fn shared_size(files: &[SharedFile]) -> i64 {
    files
        .iter()
        .filter(|file| !is_padding(&file.path.replace('\\', "/")))
        .map(|file| file.size)
        .sum()
}

/// The hard links that give the files of the source the names of the candidate: for each
/// file, its path under the folder of the links and its path under the download folder.
pub fn links(source: &[SharedFile], candidate: &[SharedFile]) -> Vec<(String, String)> {
    let Some(source) = split(source) else {
        return Vec::new();
    };
    candidate
        .iter()
        .filter(|file| !is_padding(&file.path))
        .map(|file| {
            let ours = match file.path.split_once('/') {
                Some((_, rest)) if source.folder => format!("{}/{rest}", source.root),
                _ => source.root.clone(),
            };
            (file.path.clone(), ours)
        })
        .collect()
}

/// Spaces the requests to each indexer.
#[derive(Debug, Default)]
pub struct Limiter {
    next: HashMap<i64, Instant>,
}

impl Limiter {
    /// Books the next request to an indexer and returns how long to wait before making it.
    pub fn book(&mut self, indexer_id: i64, now: Instant, spacing: Duration) -> Duration {
        let at = self.next.get(&indexer_id).map_or(now, |at| (*at).max(now));
        self.next.insert(indexer_id, at + spacing);
        at - now
    }
}

/// A cross-seed added to the torrent client.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct CrossSeed {
    pub info_hash: String,
    /// Info hash of the download whose files it shares.
    pub source_hash: String,
    pub download_id: i64,
    pub game_id: i64,
    pub client_id: i64,
    pub indexer_id: Option<i64>,
    pub indexer_name: String,
    pub name: String,
    /// Folder of the hard links made for it (local path), when it needed them.
    pub link_dir: Option<String>,
    /// The hard links, as a JSON list of local paths.
    #[serde(skip)]
    pub links: String,
    pub added_at: i64,
}

impl CrossSeed {
    pub fn link_paths(&self) -> Vec<String> {
        serde_json::from_str(&self.links).unwrap_or_default()
    }
}

const COLUMNS: &str = "info_hash, source_hash, download_id, game_id, client_id, indexer_id, \
     indexer_name, name, link_dir, links, added_at";

/// Every cross-seed, oldest first.
pub async fn list(db: &Database) -> CoreResult<Vec<CrossSeed>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM cross_seeds ORDER BY added_at, info_hash"
    ))
    .fetch_all(db.pool())
    .await?)
}

pub async fn insert(db: &Database, seed: &CrossSeed) -> CoreResult<()> {
    sqlx::query(&format!(
        "INSERT OR REPLACE INTO cross_seeds ({COLUMNS}) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
    ))
    .bind(&seed.info_hash)
    .bind(&seed.source_hash)
    .bind(seed.download_id)
    .bind(seed.game_id)
    .bind(seed.client_id)
    .bind(seed.indexer_id)
    .bind(&seed.indexer_name)
    .bind(&seed.name)
    .bind(&seed.link_dir)
    .bind(&seed.links)
    .bind(seed.added_at)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn delete(db: &Database, info_hash: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM cross_seeds WHERE info_hash = ?1")
        .bind(info_hash)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Whether a torrent was searched on an indexer recently.
pub async fn searched_recently(
    db: &Database,
    source_hash: &str,
    indexer_id: i64,
) -> CoreResult<bool> {
    let at: Option<i64> = sqlx::query_scalar(
        "SELECT searched_at FROM cross_seed_searches WHERE source_hash = ?1 AND indexer_id = ?2",
    )
    .bind(source_hash)
    .bind(indexer_id)
    .fetch_optional(db.pool())
    .await?;
    Ok(at.is_some_and(|at| now_ms() - at < SEARCH_AGAIN_MS))
}

pub async fn mark_searched(db: &Database, source_hash: &str, indexer_id: i64) -> CoreResult<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO cross_seed_searches (source_hash, indexer_id, searched_at) \
         VALUES (?1, ?2, ?3)",
    )
    .bind(source_hash)
    .bind(indexer_id)
    .bind(now_ms())
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Books up to `wanted` past downloads for the day `day`; returns how many may be searched.
pub async fn take_backfill(db: &Database, day: &str, wanted: usize) -> CoreResult<usize> {
    let used: Option<i64> =
        sqlx::query_scalar("SELECT count FROM cross_seed_backfill WHERE day = ?1")
            .bind(day)
            .fetch_optional(db.pool())
            .await?;
    let used = usize::try_from(used.unwrap_or(0)).unwrap_or(0);
    let taken = wanted.min(BACKFILL_PER_DAY.saturating_sub(used));
    if taken > 0 {
        // only the day being counted is kept
        sqlx::query("DELETE FROM cross_seed_backfill WHERE day <> ?1")
            .bind(day)
            .execute(db.pool())
            .await?;
        sqlx::query("INSERT OR REPLACE INTO cross_seed_backfill (day, count) VALUES (?1, ?2)")
            .bind(day)
            .bind(i64::try_from(used + taken).unwrap_or(i64::MAX))
            .execute(db.pool())
            .await?;
    }
    Ok(taken)
}

#[cfg(test)]
mod tests;
