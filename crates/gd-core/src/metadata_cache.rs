//! Local cache of metadata responses (Steam Store, IGDB…).
//!
//! Entries keep their content after expiry so that the application can still show the last
//! known data when a source is unavailable.

use std::collections::HashMap;

use sqlx::{QueryBuilder, Sqlite};

use crate::db::Database;
use crate::error::CoreResult;
use crate::time::now_ms;

/// A cached response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub content: String,
    pub expires_at: i64,
}

impl CacheEntry {
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        self.expires_at > now_ms
    }
}

pub async fn get(db: &Database, key: &str) -> CoreResult<Option<CacheEntry>> {
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT content, expires_at FROM metadata_cache WHERE key = ?1")
            .bind(key)
            .fetch_optional(db.pool())
            .await?;
    Ok(row.map(|(content, expires_at)| CacheEntry {
        content,
        expires_at,
    }))
}

/// Entries stored under `keys`, in one query; missing keys are left out.
pub async fn get_many(db: &Database, keys: &[String]) -> CoreResult<HashMap<String, CacheEntry>> {
    let mut entries = HashMap::with_capacity(keys.len());
    // SQLite limits the number of bound parameters.
    for chunk in keys.chunks(500) {
        let mut sql: QueryBuilder<'_, Sqlite> =
            QueryBuilder::new("SELECT key, content, expires_at FROM metadata_cache WHERE key IN (");
        let mut list = sql.separated(", ");
        for key in chunk {
            list.push_bind(key.as_str());
        }
        sql.push(")");
        let rows: Vec<(String, String, i64)> = sql.build_query_as().fetch_all(db.pool()).await?;
        for (key, content, expires_at) in rows {
            entries.insert(
                key,
                CacheEntry {
                    content,
                    expires_at,
                },
            );
        }
    }
    Ok(entries)
}

/// Stores `content` for `ttl_ms` milliseconds.
pub async fn put(
    db: &Database,
    key: &str,
    source: &str,
    content: &str,
    ttl_ms: i64,
) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO metadata_cache (key, source, content, expires_at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT (key) DO UPDATE SET source = excluded.source, content = excluded.content, \
         expires_at = excluded.expires_at",
    )
    .bind(key)
    .bind(source)
    .bind(content)
    .bind(now_ms().saturating_add(ttl_ms))
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Removes entries that expired before `before_ms`. Returns the number of removed entries.
pub async fn purge_expired_before(db: &Database, before_ms: i64) -> CoreResult<u64> {
    let result = sqlx::query("DELETE FROM metadata_cache WHERE expires_at < ?1")
        .bind(before_ms)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected())
}

/// Removes every entry of a source (e.g. after the IGDB credentials changed).
pub async fn clear_source(db: &Database, source: &str) -> CoreResult<u64> {
    let result = sqlx::query("DELETE FROM metadata_cache WHERE source = ?1")
        .bind(source)
        .execute(db.pool())
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn put_get_and_expire() {
        let db = Database::in_memory().await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap(), None);

        put(&db, "k", "steam", "{\"a\":1}", 60_000).await.unwrap();
        let entry = get(&db, "k").await.unwrap().unwrap();
        assert_eq!(entry.content, "{\"a\":1}");
        assert!(entry.is_fresh(now_ms()));

        put(&db, "k", "steam", "{\"a\":2}", -1).await.unwrap();
        let entry = get(&db, "k").await.unwrap().unwrap();
        assert_eq!(entry.content, "{\"a\":2}");
        assert!(!entry.is_fresh(now_ms()));

        assert_eq!(purge_expired_before(&db, now_ms()).await.unwrap(), 1);
        assert_eq!(get(&db, "k").await.unwrap(), None);
    }

    #[tokio::test]
    async fn clear_source_only_touches_that_source() {
        let db = Database::in_memory().await.unwrap();
        put(&db, "a", "igdb", "1", 60_000).await.unwrap();
        put(&db, "b", "steam", "2", 60_000).await.unwrap();
        assert_eq!(clear_source(&db, "igdb").await.unwrap(), 1);
        assert!(get(&db, "b").await.unwrap().is_some());
    }

    #[tokio::test]
    async fn get_many_returns_the_stored_keys() {
        let db = Database::in_memory().await.unwrap();
        put(&db, "a", "steam", "1", 60_000).await.unwrap();
        put(&db, "b", "steam", "2", -1).await.unwrap();
        let keys: Vec<String> = ["a", "b", "c"].iter().map(|k| (*k).to_owned()).collect();
        let entries = get_many(&db, &keys).await.unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries["a"].content, "1");
        assert!(!entries["b"].is_fresh(now_ms()));
        assert!(get_many(&db, &[]).await.unwrap().is_empty());
    }
}
