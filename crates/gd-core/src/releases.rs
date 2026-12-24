//! Releases found by a manual search.

use serde::Serialize;
use serde_json::Value;

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;
use crate::version::GameVersion;

/// A release proposed by an indexer for a game.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: i64,
    pub game_id: i64,
    pub indexer_id: Option<i64>,
    pub indexer_name: Option<String>,
    pub guid: String,
    pub title: String,
    pub size: Option<i64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub info_hash: Option<String>,
    /// Download link without API key. Not sent to the interface.
    #[serde(skip)]
    pub link: Option<String>,
    /// Magnet link. Not sent to the interface.
    #[serde(skip)]
    pub magnet: Option<String>,
    pub has_download: bool,
    pub published_at: Option<i64>,
    pub version: Option<String>,
    pub languages: Vec<String>,
    pub release_type: Option<String>,
    pub release_group: Option<String>,
    /// Full result of the release name analysis.
    pub parsed: Value,
    /// Risk indicators computed before download.
    pub risk_flags: Value,
    pub relevance: Option<f64>,
    /// `probable` or `confirmed` for a password-protected archive.
    pub protection: Option<String>,
    pub created_at: i64,
}

impl Release {
    /// An update or a DLC, without the game.
    pub fn is_partial(&self) -> bool {
        matches!(
            self.release_type.as_deref(),
            Some("update_only" | "dlc_only")
        )
    }

    /// An update that gives its number instead of its version (`Update.3`).
    pub fn is_numbered_update(&self) -> bool {
        self.parsed.get("updateNumber").is_some_and(Value::is_u64)
    }

    /// Version an update starts from (`v1.2.to.v1.3`).
    pub fn from_version(&self) -> Option<String> {
        parsed_text(&self.parsed, "fromVersion")
    }

    /// Version and build read in the name of the release.
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), parsed_text(&self.parsed, "build"))
    }

    /// DLC of the game the release is named after.
    pub fn dlc_appid(&self) -> Option<i64> {
        self.parsed.get("dlc")?.get("appid")?.as_i64()
    }

    /// Named after a DLC, without a hint about the game being there too.
    pub fn may_be_dlc(&self) -> bool {
        is_unsure(&self.parsed)
    }
}

fn is_unsure(parsed: &Value) -> bool {
    parsed["dlc"]["content"] == "unsure"
}

fn parsed_text(parsed: &Value, field: &str) -> Option<String> {
    parsed.get(field)?.as_str().map(str::to_owned)
}

#[derive(sqlx::FromRow)]
struct ReleaseRow {
    id: i64,
    game_id: i64,
    indexer_id: Option<i64>,
    indexer_name: Option<String>,
    guid: String,
    title: String,
    size: Option<i64>,
    seeders: Option<i64>,
    leechers: Option<i64>,
    info_hash: Option<String>,
    link: Option<String>,
    magnet: Option<String>,
    published_at: Option<i64>,
    version: Option<String>,
    languages: String,
    release_type: Option<String>,
    release_group: Option<String>,
    parsed: String,
    risk_flags: String,
    relevance: Option<f64>,
    protection: Option<String>,
    created_at: i64,
}

impl From<ReleaseRow> for Release {
    fn from(row: ReleaseRow) -> Self {
        Self {
            id: row.id,
            game_id: row.game_id,
            indexer_id: row.indexer_id,
            indexer_name: row.indexer_name,
            guid: row.guid,
            title: row.title,
            size: row.size,
            seeders: row.seeders,
            leechers: row.leechers,
            info_hash: row.info_hash,
            has_download: row.link.is_some() || row.magnet.is_some(),
            link: row.link,
            magnet: row.magnet,
            published_at: row.published_at,
            version: row.version,
            languages: serde_json::from_str(&row.languages).unwrap_or_default(),
            release_type: row.release_type,
            release_group: row.release_group,
            parsed: serde_json::from_str(&row.parsed).unwrap_or(Value::Null),
            risk_flags: serde_json::from_str(&row.risk_flags).unwrap_or(Value::Array(vec![])),
            relevance: row.relevance,
            protection: row.protection,
            created_at: row.created_at,
        }
    }
}

const SELECT: &str = "SELECT r.id, r.game_id, r.indexer_id, i.name AS indexer_name, r.guid, \
     r.title, r.size, r.seeders, r.leechers, r.info_hash, r.link, r.magnet, r.published_at, \
     r.version, r.languages, r.release_type, r.release_group, r.parsed, r.risk_flags, \
     r.relevance, r.protection, r.created_at FROM releases r \
     LEFT JOIN indexers i ON i.id = r.indexer_id";

/// A release to store.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewRelease {
    pub indexer_id: Option<i64>,
    pub guid: String,
    pub title: String,
    pub size: Option<i64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub info_hash: Option<String>,
    pub link: Option<String>,
    pub magnet: Option<String>,
    pub published_at: Option<i64>,
    pub version: Option<String>,
    pub languages: Vec<String>,
    pub release_type: Option<String>,
    pub release_group: Option<String>,
    pub parsed: Value,
    pub risk_flags: Value,
    pub relevance: Option<f64>,
    pub protection: Option<String>,
}

impl NewRelease {
    /// Version and build read in the name of the release.
    pub fn game_version(&self) -> GameVersion {
        GameVersion::new(self.version.clone(), parsed_text(&self.parsed, "build"))
    }

    /// Version an update starts from (`v1.2.to.v1.3`).
    pub fn from_version(&self) -> Option<String> {
        parsed_text(&self.parsed, "fromVersion")
    }

    /// Named after a DLC, without a hint about the game being there too.
    pub fn may_be_dlc(&self) -> bool {
        is_unsure(&self.parsed)
    }
}

/// Stores the results of a search (updating releases already known by guid) and returns
/// them in the same order.
pub async fn save_search_results(
    db: &Database,
    game_id: i64,
    results: &[NewRelease],
) -> CoreResult<Vec<Release>> {
    let mut tx = db.pool().begin().await?;
    let now = now_ms();
    let mut ids = Vec::with_capacity(results.len());
    for release in results {
        let id = sqlx::query_scalar::<_, i64>(
            "INSERT INTO releases (game_id, indexer_id, guid, title, size, seeders, leechers, \
             info_hash, link, magnet, published_at, version, languages, release_type, \
             release_group, parsed, risk_flags, relevance, protection, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20) \
             ON CONFLICT (game_id, guid) DO UPDATE SET indexer_id = excluded.indexer_id, \
             title = excluded.title, size = excluded.size, seeders = excluded.seeders, \
             leechers = excluded.leechers, info_hash = COALESCE(excluded.info_hash, info_hash), \
             link = excluded.link, magnet = excluded.magnet, \
             published_at = excluded.published_at, version = excluded.version, \
             languages = excluded.languages, release_type = excluded.release_type, \
             release_group = excluded.release_group, parsed = excluded.parsed, \
             risk_flags = excluded.risk_flags, relevance = excluded.relevance, \
             protection = CASE WHEN protection = 'confirmed' THEN protection \
             ELSE COALESCE(excluded.protection, protection) END \
             RETURNING id",
        )
        .bind(game_id)
        .bind(release.indexer_id)
        .bind(&release.guid)
        .bind(&release.title)
        .bind(release.size)
        .bind(release.seeders)
        .bind(release.leechers)
        .bind(&release.info_hash)
        .bind(&release.link)
        .bind(&release.magnet)
        .bind(release.published_at)
        .bind(&release.version)
        .bind(serde_json::to_string(&release.languages)?)
        .bind(&release.release_type)
        .bind(&release.release_group)
        .bind(release.parsed.to_string())
        .bind(release.risk_flags.to_string())
        .bind(release.relevance)
        .bind(&release.protection)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        ids.push(id);
    }
    tx.commit().await?;

    let mut releases = Vec::with_capacity(ids.len());
    for id in ids {
        releases.push(get(db, id).await?);
    }
    Ok(releases)
}

/// Labels a release as a password-protected archive (a confirmed protection is never
/// lowered).
pub async fn set_protection(
    db: &Database,
    id: i64,
    protection: crate::protected_releases::Protection,
) -> CoreResult<()> {
    sqlx::query(
        "UPDATE releases SET protection = \
         CASE WHEN protection = 'confirmed' THEN protection ELSE ?1 END WHERE id = ?2",
    )
    .bind(protection.as_str())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn get(db: &Database, id: i64) -> CoreResult<Release> {
    let row: Option<ReleaseRow> = sqlx::query_as(&format!("{SELECT} WHERE r.id = ?1"))
        .bind(id)
        .fetch_optional(db.pool())
        .await?;
    row.map(Release::from)
        .ok_or_else(|| CoreError::NotFound(format!("release #{id}")))
}

/// Releases of a game, most seeded first.
pub async fn list_for_game(db: &Database, game_id: i64) -> CoreResult<Vec<Release>> {
    let rows: Vec<ReleaseRow> = sqlx::query_as(&format!(
        "{SELECT} WHERE r.game_id = ?1 ORDER BY r.seeders DESC NULLS LAST, r.id ASC"
    ))
    .bind(game_id)
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(Release::from).collect())
}

/// Updates the info hash once it is known (e.g. after reading the `.torrent` file).
pub async fn set_info_hash(db: &Database, id: i64, info_hash: &str) -> CoreResult<()> {
    sqlx::query("UPDATE releases SET info_hash = ?1 WHERE id = ?2")
        .bind(info_hash.to_ascii_lowercase())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexers::{self, IndexerInput, IndexerSource};
    use crate::test_support::{database_with_game, game};
    use serde_json::json;

    async fn setup() -> (Database, i64, i64) {
        let (db, game_id) = database_with_game(&game(1, "Game")).await;
        let indexer = indexers::insert(
            &db,
            &IndexerInput {
                name: "Indexer".into(),
                url: "http://localhost/api".into(),
                categories: vec![],
                priority: 25,
                enabled: true,
                trusted: false,
                private: false,
            },
            IndexerSource::Manual,
            None,
        )
        .await
        .unwrap();
        (db, game_id, indexer.id)
    }

    fn release(indexer_id: i64, guid: &str, seeders: i64) -> NewRelease {
        NewRelease {
            indexer_id: Some(indexer_id),
            guid: guid.into(),
            title: format!("Game-{guid}"),
            size: Some(1_000),
            seeders: Some(seeders),
            link: Some("http://localhost/dl/1".into()),
            languages: vec!["FR".into()],
            parsed: json!({ "version": "1.0" }),
            risk_flags: json!([{ "code": "no_seeders" }]),
            relevance: Some(0.9),
            ..NewRelease::default()
        }
    }

    #[tokio::test]
    async fn save_and_update_by_guid() {
        let (db, game_id, indexer_id) = setup().await;
        let saved = save_search_results(
            &db,
            game_id,
            &[release(indexer_id, "a", 5), release(indexer_id, "b", 50)],
        )
        .await
        .unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].indexer_name.as_deref(), Some("Indexer"));
        assert_eq!(saved[0].languages, ["FR"]);
        assert!(saved[0].has_download);
        assert_eq!(saved[0].risk_flags[0]["code"], "no_seeders");

        let again = save_search_results(&db, game_id, &[release(indexer_id, "a", 7)])
            .await
            .unwrap();
        assert_eq!(again[0].id, saved[0].id);
        assert_eq!(again[0].seeders, Some(7));

        let listed = list_for_game(&db, game_id).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].guid, "b");

        set_info_hash(&db, saved[0].id, "ABCDEF").await.unwrap();
        assert_eq!(
            get(&db, saved[0].id).await.unwrap().info_hash.as_deref(),
            Some("abcdef")
        );
    }

    #[tokio::test]
    async fn deleting_the_indexer_keeps_the_release() {
        let (db, game_id, indexer_id) = setup().await;
        let saved = save_search_results(&db, game_id, &[release(indexer_id, "a", 1)])
            .await
            .unwrap();
        indexers::delete(&db, indexer_id).await.unwrap();
        let release = get(&db, saved[0].id).await.unwrap();
        assert_eq!(release.indexer_id, None);
        assert_eq!(release.indexer_name, None);
    }

    #[test]
    fn links_are_not_serialized() {
        let release = Release {
            id: 1,
            game_id: 1,
            indexer_id: None,
            indexer_name: None,
            guid: "g".into(),
            title: "t".into(),
            size: None,
            seeders: None,
            leechers: None,
            info_hash: None,
            link: Some("http://secret-link".into()),
            magnet: Some("magnet:?xt=secret".into()),
            has_download: true,
            published_at: None,
            version: None,
            languages: vec![],
            release_type: None,
            release_group: None,
            parsed: Value::Null,
            risk_flags: Value::Null,
            relevance: None,
            protection: None,
            created_at: 0,
        };
        let json = serde_json::to_string(&release).unwrap();
        assert!(!json.contains("secret"));
    }
}
