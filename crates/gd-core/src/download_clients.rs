//! Torrent client configuration: qBittorrent, Transmission, Deluge, µTorrent or the
//! integrated client. One entry per kind; the enabled one receives the new downloads, the
//! others keep those they were given.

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
    /// `qbittorrent`, `transmission`, `deluge`, `utorrent` or `builtin`.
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
    pub builtin: BuiltinSettings,
    pub enabled: bool,
}

/// Kind of the integrated client.
pub const BUILTIN: &str = "builtin";

/// Settings of the integrated client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BuiltinSettings {
    pub listen_port: u16,
    pub upnp: bool,
    /// KiB/s.
    pub download_limit: Option<u32>,
    pub upload_limit: Option<u32>,
    /// Sharing stops at this ratio; `None` for no limit.
    pub ratio_limit: Option<f64>,
    /// Sharing stops after this time.
    pub seed_minutes: Option<u32>,
    /// `host:port` of a SOCKS5 proxy (its user name is that of the client).
    pub proxy: Option<String>,
}

/// Port of incoming connections by default (cinearr uses 51420 on the same computer).
pub const DEFAULT_PORT: u16 = 51421;

impl Default for BuiltinSettings {
    fn default() -> Self {
        Self {
            listen_port: DEFAULT_PORT,
            upnp: false,
            download_limit: None,
            upload_limit: None,
            ratio_limit: Some(1.0),
            seed_minutes: None,
            proxy: None,
        }
    }
}

/// Kinds of client accepted by the database.
pub const KINDS: [&str; 5] = ["qbittorrent", "transmission", "deluge", "utorrent", BUILTIN];

/// Settings of the client, as saved from the interface.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientInput {
    pub kind: String,
    pub url: String,
    pub username: Option<String>,
    pub category: String,
    pub save_path: Option<String>,
    pub builtin: BuiltinSettings,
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
    listen_port: u16,
    upnp: bool,
    download_limit: Option<u32>,
    upload_limit: Option<u32>,
    ratio_limit: Option<f64>,
    seed_minutes: Option<u32>,
    proxy: Option<String>,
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
            builtin: BuiltinSettings {
                listen_port: row.listen_port,
                upnp: row.upnp,
                download_limit: row.download_limit,
                upload_limit: row.upload_limit,
                ratio_limit: row.ratio_limit,
                seed_minutes: row.seed_minutes,
                proxy: row.proxy,
            },
            enabled: row.enabled,
        }
    }
}

const COLUMNS: &str = "id, kind, url, username, credentials_ref, category, save_path, \
     listen_port, upnp, download_limit, upload_limit, ratio_limit, seed_minutes, proxy, enabled";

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

/// The chosen client, if any.
pub async fn get_default(db: &Database) -> CoreResult<Option<DownloadClient>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM download_clients ORDER BY enabled DESC, updated_at DESC LIMIT 1"
    ))
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(DownloadClient::from))
}

/// The saved client of a kind, if any.
pub async fn find_kind(db: &Database, kind: &str) -> CoreResult<Option<DownloadClient>> {
    let row: Option<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM download_clients WHERE kind = ?1 ORDER BY id LIMIT 1"
    ))
    .bind(kind)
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

/// Creates or updates the client of a kind and makes it the chosen one.
pub async fn save_default(db: &Database, input: &ClientInput) -> CoreResult<DownloadClient> {
    let kind = input.kind.trim();
    if !KINDS.contains(&kind) {
        return Err(CoreError::Invalid(format!(
            "unknown torrent client {kind:?}"
        )));
    }
    let url = if kind == BUILTIN {
        ""
    } else {
        let url = input.url.trim().trim_end_matches('/');
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(CoreError::Invalid(
                "the Web UI address must start with http:// or https://".into(),
            ));
        }
        url
    };
    let category = match input.category.trim() {
        "" => DEFAULT_CATEGORY,
        category => category,
    };
    let username = optional(input.username.as_deref());
    let save_path = optional(input.save_path.as_deref());
    let builtin = &input.builtin;
    let now = now_ms();
    let existing = find_kind(db, kind).await?;
    let mut transaction = db.pool().begin().await?;
    sqlx::query("UPDATE download_clients SET enabled = 0")
        .execute(&mut *transaction)
        .await?;
    let statement = match existing {
        Some(_) => {
            "UPDATE download_clients SET kind = ?1, url = ?2, username = ?3, category = ?4, \
             save_path = ?5, listen_port = ?6, upnp = ?7, download_limit = ?8, \
             upload_limit = ?9, ratio_limit = ?10, seed_minutes = ?11, proxy = ?12, \
             enabled = 1, updated_at = ?13 WHERE id = ?14 RETURNING id"
        }
        None => {
            "INSERT INTO download_clients (kind, url, username, category, save_path, \
             listen_port, upnp, download_limit, upload_limit, ratio_limit, seed_minutes, \
             proxy, enabled, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13, ?13) \
             RETURNING id"
        }
    };
    let mut query = sqlx::query_scalar::<_, i64>(statement)
        .bind(kind)
        .bind(url)
        .bind(&username)
        .bind(category)
        .bind(&save_path)
        .bind(builtin.listen_port)
        .bind(builtin.upnp)
        .bind(builtin.download_limit)
        .bind(builtin.upload_limit)
        .bind(builtin.ratio_limit)
        .bind(builtin.seed_minutes)
        .bind(optional(builtin.proxy.as_deref()))
        .bind(now);
    if let Some(existing) = &existing {
        query = query.bind(existing.id);
    }
    let id = query.fetch_one(&mut *transaction).await?;
    transaction.commit().await?;
    get(db, id).await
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
        // one entry per kind: the previous one stays for the downloads it was given
        assert_ne!(updated.id, created.id);
        assert!(!get(&db, created.id).await.unwrap().enabled);
        assert_eq!(get_default(&db).await.unwrap().unwrap().id, updated.id);
        assert_eq!(updated.kind, "transmission");
        assert_eq!(updated.url, "http://192.168.1.2:9091");
        assert_eq!(updated.username.as_deref(), Some("alice"));
        assert_eq!(updated.category, "jeux");
        assert_eq!(updated.save_path.as_deref(), Some("D:\\Torrents"));

        set_credentials_ref(&db, created.id, Some("download_client.1.credentials"))
            .await
            .unwrap();
        assert!(get(&db, created.id).await.unwrap().has_credentials);
        let again = save_default(&db, &input("qbittorrent", "http://localhost:8080"))
            .await
            .unwrap();
        assert_eq!(again.id, created.id);
        assert!(again.has_credentials && again.enabled);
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
