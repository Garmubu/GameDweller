//! Torrent client configuration: one client, qBittorrent, Transmission, Deluge or µTorrent.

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
    /// `qbittorrent`, `transmission`, `deluge` or `utorrent`.
    pub kind: String,
    pub url: String,
    /// User name (the password is in the Credential Manager). Clients configured by 0.1
    /// keep it in the Credential Manager entry.
    pub username: Option<String>,
    #[serde(skip)]
    pub credentials_ref: Option<String>,
    pub has_credentials: bool,
    pub category: String,
    /// Download folder given to the client.
    pub save_path: Option<String>,
    pub enabled: bool,
}

/// Kinds of client accepted by the database.
pub const KINDS: [&str; 4] = ["qbittorrent", "transmission", "deluge", "utorrent"];

/// Settings of the client, as saved from the interface.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientInput {
    pub kind: String,
    pub url: String,
    pub username: Option<String>,
    pub category: String,
    pub save_path: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    kind: String,
    url: String,
    username: Option<String>,
    credentials_ref: Option<String>,
    category: String,
    save_path: Option<String>,
    enabled: bool,
}

impl From<Row> for DownloadClient {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            url: row.url,
            username: row.username,
            has_credentials: row.credentials_ref.is_some(),
            credentials_ref: row.credentials_ref,
            category: row.category,
            save_path: row.save_path,
            enabled: row.enabled,
        }
    }
}

const COLUMNS: &str = "id, kind, url, username, credentials_ref, category, save_path, enabled";

fn optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// User name and password of a client, stored as JSON in the Credential Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ClientCredentials {
    pub username: String,
    pub password: String,
}

/// The configured client, if any.
pub async fn get_default(db: &Database) -> CoreResult<Option<DownloadClient>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM download_clients ORDER BY id LIMIT 1"
    ))
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(DownloadClient::from))
}

pub async fn get(db: &Database, id: i64) -> CoreResult<DownloadClient> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM download_clients WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(db.pool())
    .await?;
    row.map(DownloadClient::from)
        .ok_or_else(|| CoreError::NotFound(format!("download client #{id}")))
}

/// Creates or updates the client.
pub async fn save_default(db: &Database, input: &ClientInput) -> CoreResult<DownloadClient> {
    let kind = input.kind.trim();
    if !KINDS.contains(&kind) {
        return Err(CoreError::Invalid(format!(
            "unknown torrent client {kind:?}"
        )));
    }
    let url = input.url.trim().trim_end_matches('/');
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(CoreError::Invalid(
            "the Web UI address must start with http:// or https://".into(),
        ));
    }
    let category = match input.category.trim() {
        "" => DEFAULT_CATEGORY,
        category => category,
    };
    let username = optional(input.username.as_deref());
    let save_path = optional(input.save_path.as_deref());
    let now = now_ms();
    match get_default(db).await? {
        Some(existing) => {
            sqlx::query(
                "UPDATE download_clients SET kind = ?1, url = ?2, username = ?3, category = ?4, \
                 save_path = ?5, updated_at = ?6 WHERE id = ?7",
            )
            .bind(kind)
            .bind(url)
            .bind(&username)
            .bind(category)
            .bind(&save_path)
            .bind(now)
            .bind(existing.id)
            .execute(db.pool())
            .await?;
            get(db, existing.id).await
        }
        None => {
            let id = sqlx::query_scalar::<_, i64>(
                "INSERT INTO download_clients (kind, url, username, category, save_path, enabled, \
                 created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?6) RETURNING id",
            )
            .bind(kind)
            .bind(url)
            .bind(&username)
            .bind(category)
            .bind(&save_path)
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

    fn input(kind: &str, url: &str) -> ClientInput {
        ClientInput {
            kind: kind.into(),
            url: url.into(),
            ..ClientInput::default()
        }
    }

    #[tokio::test]
    async fn save_and_update_the_default_client() {
        let db = Database::in_memory().await.unwrap();
        assert!(get_default(&db).await.unwrap().is_none());
        let created = save_default(&db, &input("qbittorrent", "http://localhost:8080/"))
            .await
            .unwrap();
        assert_eq!(created.kind, "qbittorrent");
        assert_eq!(created.url, "http://localhost:8080");
        assert_eq!(created.category, DEFAULT_CATEGORY);
        assert_eq!(created.username, None);
        assert!(!created.has_credentials);

        let updated = save_default(
            &db,
            &ClientInput {
                username: Some(" alice ".into()),
                category: "jeux".into(),
                save_path: Some("D:\\Torrents".into()),
                ..input("transmission", "http://192.168.1.2:9091")
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.kind, "transmission");
        assert_eq!(updated.url, "http://192.168.1.2:9091");
        assert_eq!(updated.username.as_deref(), Some("alice"));
        assert_eq!(updated.category, "jeux");
        assert_eq!(updated.save_path.as_deref(), Some("D:\\Torrents"));

        set_credentials_ref(&db, created.id, Some("download_client.1.credentials"))
            .await
            .unwrap();
        assert!(get(&db, created.id).await.unwrap().has_credentials);
        assert!(
            save_default(&db, &input("qbittorrent", "localhost:8080"))
                .await
                .is_err()
        );
        assert!(
            save_default(&db, &input("rtorrent", "http://localhost"))
                .await
                .is_err()
        );
    }
}
