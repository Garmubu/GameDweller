//! Torrent client configuration (one qBittorrent client in version 0.1).

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// Category used for every torrent sent by GameDweller.
pub const DEFAULT_CATEGORY: &str = "gamedweller";

/// A configured torrent client. Credentials are never part of this structure.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClient {
    pub id: i64,
    /// Always `qbittorrent` in version 0.1.
    pub kind: String,
    pub url: String,
    #[serde(skip)]
    pub credentials_ref: Option<String>,
    pub has_credentials: bool,
    pub category: String,
    pub enabled: bool,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    kind: String,
    url: String,
    credentials_ref: Option<String>,
    category: String,
    enabled: bool,
}

impl From<Row> for DownloadClient {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            url: row.url,
            has_credentials: row.credentials_ref.is_some(),
            credentials_ref: row.credentials_ref,
            category: row.category,
            enabled: row.enabled,
        }
    }
}

/// User name and password of a client, stored as JSON in the Credential Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ClientCredentials {
    pub username: String,
    pub password: String,
}

/// The configured client, if any.
pub async fn get_default(db: &Database) -> CoreResult<Option<DownloadClient>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, kind, url, credentials_ref, category, enabled FROM download_clients \
         ORDER BY id LIMIT 1",
    )
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(DownloadClient::from))
}

pub async fn get(db: &Database, id: i64) -> CoreResult<DownloadClient> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, kind, url, credentials_ref, category, enabled FROM download_clients WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(db.pool())
    .await?;
    row.map(DownloadClient::from)
        .ok_or_else(|| CoreError::NotFound(format!("download client #{id}")))
}

/// Creates or updates the qBittorrent client.
pub async fn save_default(db: &Database, url: &str) -> CoreResult<DownloadClient> {
    let url = url.trim().trim_end_matches('/');
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(CoreError::Invalid(
            "the Web UI address must start with http:// or https://".into(),
        ));
    }
    let now = now_ms();
    match get_default(db).await? {
        Some(existing) => {
            sqlx::query("UPDATE download_clients SET url = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(url)
                .bind(now)
                .bind(existing.id)
                .execute(db.pool())
                .await?;
            get(db, existing.id).await
        }
        None => {
            let id = sqlx::query_scalar::<_, i64>(
                "INSERT INTO download_clients (kind, url, category, enabled, created_at, updated_at) \
                 VALUES ('qbittorrent', ?1, ?2, 1, ?3, ?3) RETURNING id",
            )
            .bind(url)
            .bind(DEFAULT_CATEGORY)
            .bind(now)
            .fetch_one(db.pool())
            .await?;
            get(db, id).await
        }
    }
}

pub async fn set_credentials_ref(
    db: &Database,
    id: i64,
    reference: Option<&str>,
) -> CoreResult<()> {
    sqlx::query("UPDATE download_clients SET credentials_ref = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(reference)
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn save_and_update_the_default_client() {
        let db = Database::in_memory().await.unwrap();
        assert!(get_default(&db).await.unwrap().is_none());
        let created = save_default(&db, "http://localhost:8080/").await.unwrap();
        assert_eq!(created.url, "http://localhost:8080");
        assert_eq!(created.category, DEFAULT_CATEGORY);
        assert!(!created.has_credentials);

        let updated = save_default(&db, "http://192.168.1.2:8080").await.unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.url, "http://192.168.1.2:8080");

        set_credentials_ref(&db, created.id, Some("download_client.1.credentials"))
            .await
            .unwrap();
        assert!(get(&db, created.id).await.unwrap().has_credentials);
        assert!(save_default(&db, "localhost:8080").await.is_err());
    }
}
