//! Torrents of the integrated client, in queue order.

use serde::Serialize;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// A torrent of the integrated client.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinTorrent {
    /// Lower case hexadecimal.
    pub info_hash: String,
    pub name: String,
    /// Download folder.
    pub folder: String,
    /// Folder or file of the torrent in it, once its files are known.
    pub root: Option<String>,
    /// Magnet link whose file list is not received yet.
    pub magnet: Option<String>,
    /// Indexes of the files left out.
    pub excluded: Vec<usize>,
    pub position: i64,
    pub paused: bool,
    pub private: bool,
    /// Bytes of the wanted files, and those already there.
    pub size: i64,
    pub done: i64,
    pub received: i64,
    pub uploaded: i64,
    pub seed_seconds: i64,
    /// Shared once finished.
    pub sharing: bool,
    /// Sharing restarted by hand: the limits no longer apply.
    pub unlimited: bool,
    /// Only shares files already there (cross-seed): never in the queue, never written.
    pub seed_only: bool,
    pub error: Option<String>,
    pub added_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    info_hash: String,
    name: String,
    folder: String,
    root: Option<String>,
    magnet: Option<String>,
    excluded: String,
    position: i64,
    paused: bool,
    private: bool,
    size: i64,
    done: i64,
    received: i64,
    uploaded: i64,
    seed_seconds: i64,
    sharing: bool,
    unlimited: bool,
    seed_only: bool,
    error: Option<String>,
    added_at: i64,
    finished_at: Option<i64>,
}

impl From<Row> for BuiltinTorrent {
    fn from(row: Row) -> Self {
        Self {
            info_hash: row.info_hash,
            name: row.name,
            folder: row.folder,
            root: row.root,
            magnet: row.magnet,
            excluded: serde_json::from_str(&row.excluded).unwrap_or_default(),
            position: row.position,
            paused: row.paused,
            private: row.private,
            size: row.size,
            done: row.done,
            received: row.received,
            uploaded: row.uploaded,
            seed_seconds: row.seed_seconds,
            sharing: row.sharing,
            unlimited: row.unlimited,
            seed_only: row.seed_only,
            error: row.error,
            added_at: row.added_at,
            finished_at: row.finished_at,
        }
    }
}

/// A torrent to add, at the end of the queue.
#[derive(Debug, Clone, Default)]
pub struct NewTorrent {
    pub info_hash: String,
    pub name: String,
    pub folder: String,
    pub root: Option<String>,
    pub magnet: Option<String>,
    pub private: bool,
    pub size: i64,
    pub paused: bool,
    pub seed_only: bool,
}

const COLUMNS: &str = "info_hash, name, folder, root, magnet, excluded, position, paused, \
     private, size, done, received, uploaded, seed_seconds, sharing, unlimited, seed_only, error, \
     added_at, finished_at";

/// Every torrent, in queue order.
pub async fn list(db: &Database) -> CoreResult<Vec<BuiltinTorrent>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM builtin_torrents ORDER BY position, added_at"
    ))
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(BuiltinTorrent::from).collect())
}

pub async fn find(db: &Database, info_hash: &str) -> CoreResult<Option<BuiltinTorrent>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM builtin_torrents WHERE info_hash = ?1"
    ))
    .bind(info_hash)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(BuiltinTorrent::from))
}

pub async fn get(db: &Database, info_hash: &str) -> CoreResult<BuiltinTorrent> {
    find(db, info_hash)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("torrent {info_hash}")))
}

/// Adds a torrent at the end of the queue.
pub async fn insert(db: &Database, torrent: &NewTorrent) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO builtin_torrents (info_hash, name, folder, root, magnet, private, size, \
         paused, position, added_at, seed_only, done, finished_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
         (SELECT COALESCE(MAX(position), 0) + 1 FROM builtin_torrents), ?9, ?10, \
         CASE WHEN ?10 THEN ?7 ELSE 0 END, CASE WHEN ?10 THEN ?9 END)",
    )
    .bind(&torrent.info_hash)
    .bind(&torrent.name)
    .bind(&torrent.folder)
    .bind(&torrent.root)
    .bind(&torrent.magnet)
    .bind(torrent.private)
    .bind(torrent.size)
    .bind(torrent.paused)
    .bind(now_ms())
    .bind(torrent.seed_only)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Saves every field that changes during the life of a torrent.
pub async fn save(db: &Database, torrent: &BuiltinTorrent) -> CoreResult<()> {
    let excluded = serde_json::to_string(&torrent.excluded).unwrap_or_else(|_| "[]".into());
    sqlx::query(
        "UPDATE builtin_torrents SET name = ?2, root = ?3, magnet = ?4, excluded = ?5, \
         position = ?6, paused = ?7, private = ?8, size = ?9, done = ?10, received = ?11, \
         uploaded = ?12, seed_seconds = ?13, sharing = ?14, unlimited = ?15, error = ?16, \
         finished_at = ?17 WHERE info_hash = ?1",
    )
    .bind(&torrent.info_hash)
    .bind(&torrent.name)
    .bind(&torrent.root)
    .bind(&torrent.magnet)
    .bind(excluded)
    .bind(torrent.position)
    .bind(torrent.paused)
    .bind(torrent.private)
    .bind(torrent.size)
    .bind(torrent.done)
    .bind(torrent.received)
    .bind(torrent.uploaded)
    .bind(torrent.seed_seconds)
    .bind(torrent.sharing)
    .bind(torrent.unlimited)
    .bind(&torrent.error)
    .bind(torrent.finished_at)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn delete(db: &Database, info_hash: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM builtin_torrents WHERE info_hash = ?1")
        .bind(info_hash)
        .execute(db.pool())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn torrents_keep_their_order_and_state() {
        let db = Database::in_memory().await.unwrap();
        for hash in ["b", "a"] {
            let new = NewTorrent {
                info_hash: hash.into(),
                name: hash.into(),
                folder: "D:\\Downloads".into(),
                paused: true,
                ..NewTorrent::default()
            };
            insert(&db, &new).await.unwrap();
        }
        let torrents = list(&db).await.unwrap();
        assert_eq!(torrents[0].info_hash, "b");
        assert!(torrents[0].sharing && torrents[0].paused);
        let mut second = torrents[1].clone();
        second.position = 0;
        second.excluded = vec![2];
        second.uploaded = 10;
        save(&db, &second).await.unwrap();
        assert_eq!(list(&db).await.unwrap()[0], second);
        delete(&db, "a").await.unwrap();
        assert!(find(&db, "a").await.unwrap().is_none());
        assert!(get(&db, "b").await.is_ok());
    }
}
