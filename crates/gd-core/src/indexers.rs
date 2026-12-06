//! Indexers configured by the user: sites of the definition catalog (Cardigann) and Torznab
//! feeds (some imported from Prowlarr by version 0.1).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// Torznab category "PC/Games".
pub const DEFAULT_CATEGORY: i64 = 4050;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexerSource {
    /// Torznab feed added by hand.
    Manual,
    /// Site of the definition catalog.
    Catalog,
    /// Site described by a definition of the user (`definitions/custom`).
    Custom,
    /// Torznab feed imported from Prowlarr by version 0.1.
    Prowlarr,
}

impl IndexerSource {
    pub fn as_str(self) -> &'static str {
        match self {
            IndexerSource::Manual => "manual",
            IndexerSource::Catalog => "catalog",
            IndexerSource::Custom => "custom",
            IndexerSource::Prowlarr => "prowlarr",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "catalog" => IndexerSource::Catalog,
            "custom" => IndexerSource::Custom,
            "prowlarr" => IndexerSource::Prowlarr,
            _ => IndexerSource::Manual,
        }
    }
}

/// Kind of a Torznab feed.
pub const KIND_TORZNAB: &str = "torznab";
/// Kind of a site of the catalog.
pub const KIND_CARDIGANN: &str = "cardigann";

/// A configured indexer. Secrets (API key, passwords, cookies) are never part of this
/// structure: they stay in the Windows Credential Manager.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Indexer {
    pub id: i64,
    pub name: String,
    /// `torznab` or `cardigann`.
    pub kind: String,
    /// Torznab feed, or address chosen for a site (empty: the first of its definition).
    pub url: String,
    /// Name of the Windows Credential Manager entry holding the API key.
    #[serde(skip)]
    pub api_key_ref: Option<String>,
    pub has_api_key: bool,
    pub categories: Vec<i64>,
    /// 1 (highest) to 50 (lowest).
    pub priority: i64,
    pub enabled: bool,
    /// Results of trusted indexers are not flagged when very recent.
    pub trusted: bool,
    pub source: IndexerSource,
    pub external_id: Option<i64>,
    /// Definition of a site of the catalog.
    pub definition_id: Option<String>,
    /// Non-secret settings of the definition.
    pub settings: BTreeMap<String, String>,
    /// Settings whose value is kept in the Credential Manager.
    pub secret_fields: Vec<String>,
    /// Private tracker: the definition says so, or the user ticked it for a Torznab feed.
    /// Being private does not make an indexer trusted.
    pub private: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Indexer {
    pub fn is_cardigann(&self) -> bool {
        self.kind == KIND_CARDIGANN
    }
}

#[derive(sqlx::FromRow)]
struct IndexerRow {
    id: i64,
    name: String,
    kind: String,
    url: String,
    api_key_ref: Option<String>,
    categories: String,
    priority: i64,
    enabled: bool,
    trusted: bool,
    source: String,
    external_id: Option<i64>,
    definition_id: Option<String>,
    settings: String,
    secret_fields: String,
    private: bool,
    created_at: i64,
    updated_at: i64,
}

impl From<IndexerRow> for Indexer {
    fn from(row: IndexerRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            kind: row.kind,
            url: row.url,
            has_api_key: row.api_key_ref.is_some(),
            api_key_ref: row.api_key_ref,
            categories: serde_json::from_str(&row.categories)
                .unwrap_or_else(|_| vec![DEFAULT_CATEGORY]),
            priority: row.priority,
            enabled: row.enabled,
            trusted: row.trusted,
            source: IndexerSource::parse(&row.source),
            external_id: row.external_id,
            definition_id: row.definition_id,
            settings: serde_json::from_str(&row.settings).unwrap_or_default(),
            secret_fields: serde_json::from_str(&row.secret_fields).unwrap_or_default(),
            private: row.private,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

const COLUMNS: &str = "id, name, kind, url, api_key_ref, categories, priority, enabled, trusted, \
     source, external_id, definition_id, settings, secret_fields, private, created_at, updated_at";

/// Editable fields of an indexer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerInput {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub categories: Vec<i64>,
    #[serde(default = "default_priority")]
    pub priority: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub trusted: bool,
    /// Torznab feed of a private tracker.
    #[serde(default)]
    pub private: bool,
}

fn default_priority() -> i64 {
    25
}

fn default_true() -> bool {
    true
}

impl IndexerInput {
    /// Trims and validates the input.
    pub fn normalized(&self) -> CoreResult<IndexerInput> {
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return Err(CoreError::Invalid("the indexer needs a name".into()));
        }
        let url = self.url.trim().trim_end_matches('?').to_owned();
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) || url.len() < 10 {
            return Err(CoreError::Invalid(
                "the indexer URL must start with http:// or https://".into(),
            ));
        }
        if !(1..=50).contains(&self.priority) {
            return Err(CoreError::Invalid(
                "the priority must be between 1 and 50".into(),
            ));
        }
        Ok(IndexerInput {
            name,
            url,
            categories: normalized_categories(&self.categories),
            priority: self.priority,
            enabled: self.enabled,
            trusted: self.trusted,
            private: self.private,
        })
    }
}

fn normalized_categories(categories: &[i64]) -> Vec<i64> {
    let mut categories: Vec<i64> = categories.iter().copied().filter(|c| *c > 0).collect();
    categories.sort_unstable();
    categories.dedup();
    if categories.is_empty() {
        categories.push(DEFAULT_CATEGORY);
    }
    categories
}

/// Editable fields of a site of the catalog. Secret settings are not part of it: the caller
/// stores them in the Credential Manager and records their names.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogInput {
    pub definition_id: String,
    pub name: String,
    /// Chosen address; empty for the first link of the definition.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default)]
    pub categories: Vec<i64>,
    #[serde(default = "default_priority")]
    pub priority: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub trusted: bool,
}

impl CatalogInput {
    pub fn normalized(&self) -> CoreResult<CatalogInput> {
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            return Err(CoreError::Invalid("the indexer needs a name".into()));
        }
        let definition_id = self.definition_id.trim().to_owned();
        if definition_id.is_empty() || definition_id.contains(['/', '\\', '.']) {
            return Err(CoreError::Invalid("invalid definition id".into()));
        }
        let mut url = self.url.trim().to_owned();
        if !url.is_empty() {
            let lower = url.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                url = format!("https://{url}");
            }
            if !url.ends_with('/') {
                url.push('/');
            }
        }
        if !(1..=50).contains(&self.priority) {
            return Err(CoreError::Invalid(
                "the priority must be between 1 and 50".into(),
            ));
        }
        Ok(CatalogInput {
            definition_id,
            name,
            url,
            settings: self.settings.clone(),
            categories: normalized_categories(&self.categories),
            priority: self.priority,
            enabled: self.enabled,
            trusted: self.trusted,
        })
    }
}

pub async fn insert(
    db: &Database,
    input: &IndexerInput,
    source: IndexerSource,
    external_id: Option<i64>,
) -> CoreResult<Indexer> {
    let input = input.normalized()?;
    let now = now_ms();
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO indexers (name, kind, url, categories, priority, enabled, trusted, source, \
         external_id, private, created_at, updated_at) \
         VALUES (?1, 'torznab', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10) RETURNING id",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
    .bind(source.as_str())
    .bind(external_id)
    .bind(input.private)
    .bind(now)
    .fetch_one(db.pool())
    .await?;
    get(db, id).await
}

pub async fn update(db: &Database, id: i64, input: &IndexerInput) -> CoreResult<Indexer> {
    let input = input.normalized()?;
    let result = sqlx::query(
        "UPDATE indexers SET name = ?1, url = ?2, categories = ?3, priority = ?4, enabled = ?5, \
         trusted = ?6, private = ?7, updated_at = ?8 WHERE id = ?9 AND kind = 'torznab'",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
    .bind(input.private)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("indexer #{id}")));
    }
    get(db, id).await
}

/// Adds a site of the catalog. `source` is `Catalog` or `Custom`.
pub async fn insert_catalog(
    db: &Database,
    input: &CatalogInput,
    source: IndexerSource,
    secret_fields: &[String],
) -> CoreResult<Indexer> {
    let input = input.normalized()?;
    let now = now_ms();
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO indexers (name, kind, url, categories, priority, enabled, trusted, source, \
         definition_id, settings, secret_fields, created_at, updated_at) \
         VALUES (?1, 'cardigann', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11) RETURNING id",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
    .bind(source.as_str())
    .bind(&input.definition_id)
    .bind(serde_json::to_string(&input.settings)?)
    .bind(serde_json::to_string(secret_fields)?)
    .bind(now)
    .fetch_one(db.pool())
    .await?;
    get(db, id).await
}

/// Updates a site of the catalog.
pub async fn update_catalog(
    db: &Database,
    id: i64,
    input: &CatalogInput,
    secret_fields: &[String],
) -> CoreResult<Indexer> {
    let input = input.normalized()?;
    let result = sqlx::query(
        "UPDATE indexers SET name = ?1, url = ?2, categories = ?3, priority = ?4, enabled = ?5, \
         trusted = ?6, settings = ?7, secret_fields = ?8, updated_at = ?9 \
         WHERE id = ?10 AND kind = 'cardigann'",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
    .bind(serde_json::to_string(&input.settings)?)
    .bind(serde_json::to_string(secret_fields)?)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("indexer #{id}")));
    }
    get(db, id).await
}

/// Records the name of the credential entry holding the API key (or `None`).
pub async fn set_api_key_ref(db: &Database, id: i64, reference: Option<&str>) -> CoreResult<()> {
    sqlx::query("UPDATE indexers SET api_key_ref = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(reference)
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

pub async fn set_enabled(db: &Database, id: i64, enabled: bool) -> CoreResult<()> {
    sqlx::query("UPDATE indexers SET enabled = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(enabled)
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

pub async fn get(db: &Database, id: i64) -> CoreResult<Indexer> {
    let row: Option<IndexerRow> =
        sqlx::query_as(&format!("SELECT {COLUMNS} FROM indexers WHERE id = ?1"))
            .bind(id)
            .fetch_optional(db.pool())
            .await?;
    row.map(Indexer::from)
        .ok_or_else(|| CoreError::NotFound(format!("indexer #{id}")))
}

/// Every indexer, by priority then name.
pub async fn list(db: &Database) -> CoreResult<Vec<Indexer>> {
    let rows: Vec<IndexerRow> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM indexers ORDER BY priority ASC, name COLLATE NOCASE ASC"
    ))
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(Indexer::from).collect())
}

/// Enabled indexers, by priority.
pub async fn list_enabled(db: &Database) -> CoreResult<Vec<Indexer>> {
    Ok(list(db)
        .await?
        .into_iter()
        .filter(|indexer| indexer.enabled)
        .collect())
}

pub async fn find_by_external_id(
    db: &Database,
    source: IndexerSource,
    external_id: i64,
) -> CoreResult<Option<Indexer>> {
    let row: Option<IndexerRow> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM indexers WHERE source = ?1 AND external_id = ?2"
    ))
    .bind(source.as_str())
    .bind(external_id)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(Indexer::from))
}

pub async fn delete(db: &Database, id: i64) -> CoreResult<()> {
    let result = sqlx::query("DELETE FROM indexers WHERE id = ?1")
        .bind(id)
        .execute(db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("indexer #{id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> IndexerInput {
        IndexerInput {
            name: name.into(),
            url: "http://localhost:9117/api/v2.0/indexers/test/results/torznab/".into(),
            categories: vec![],
            priority: 25,
            enabled: true,
            trusted: false,
            private: false,
        }
    }

    #[test]
    fn input_is_validated() {
        let normalized = input("  Test  ").normalized().unwrap();
        assert_eq!(normalized.name, "Test");
        assert_eq!(normalized.categories, [DEFAULT_CATEGORY]);
        assert!(input("").normalized().is_err());
        let mut bad_url = input("x");
        bad_url.url = "ftp://example.org".into();
        assert!(bad_url.normalized().is_err());
        let mut bad_priority = input("x");
        bad_priority.priority = 0;
        assert!(bad_priority.normalized().is_err());
        let mut categories = input("x");
        categories.categories = vec![4050, 4000, 4050, -1];
        assert_eq!(categories.normalized().unwrap().categories, [4000, 4050]);
    }

    #[tokio::test]
    async fn crud() {
        let db = Database::in_memory().await.unwrap();
        let created = insert(&db, &input("B"), IndexerSource::Manual, None)
            .await
            .unwrap();
        assert!(!created.has_api_key);
        assert_eq!(created.kind, "torznab");
        let mut second = input("A");
        second.priority = 10;
        insert(&db, &second, IndexerSource::Prowlarr, Some(3))
            .await
            .unwrap();

        let all = list(&db).await.unwrap();
        assert_eq!(all[0].name, "A");
        assert_eq!(all[0].source, IndexerSource::Prowlarr);

        set_api_key_ref(&db, created.id, Some("indexer.1.api_key"))
            .await
            .unwrap();
        let fetched = get(&db, created.id).await.unwrap();
        assert!(fetched.has_api_key);
        assert_eq!(fetched.api_key_ref.as_deref(), Some("indexer.1.api_key"));

        let mut changed = input("B2");
        changed.trusted = true;
        let updated = update(&db, created.id, &changed).await.unwrap();
        assert_eq!(updated.name, "B2");
        assert!(updated.trusted);

        set_enabled(&db, created.id, false).await.unwrap();
        assert_eq!(list_enabled(&db).await.unwrap().len(), 1);

        let found = find_by_external_id(&db, IndexerSource::Prowlarr, 3)
            .await
            .unwrap();
        assert_eq!(found.map(|i| i.name).as_deref(), Some("A"));

        delete(&db, created.id).await.unwrap();
        assert!(matches!(
            get(&db, created.id).await,
            Err(CoreError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn catalog_sites() {
        let db = Database::in_memory().await.unwrap();
        let mut settings = BTreeMap::new();
        settings.insert("sort".to_owned(), "seeders".to_owned());
        let input = CatalogInput {
            definition_id: "1337x".into(),
            name: " 1337x ".into(),
            url: "1337x.to".into(),
            settings,
            categories: vec![],
            priority: 20,
            enabled: true,
            trusted: false,
        };
        let created = insert_catalog(
            &db,
            &input,
            IndexerSource::Catalog,
            &["password".to_owned()],
        )
        .await
        .unwrap();
        assert!(created.is_cardigann());
        assert_eq!(created.name, "1337x");
        assert_eq!(created.url, "https://1337x.to/");
        assert_eq!(created.definition_id.as_deref(), Some("1337x"));
        assert_eq!(created.settings["sort"], "seeders");
        assert_eq!(created.secret_fields, ["password"]);
        assert_eq!(created.categories, [DEFAULT_CATEGORY]);
        assert!(!created.trusted && !created.private);

        let mut changed = input.clone();
        changed.url = String::new();
        let updated = update_catalog(&db, created.id, &changed, &[])
            .await
            .unwrap();
        assert_eq!(updated.url, "");
        assert!(updated.secret_fields.is_empty());
        // a Torznab update does not touch a catalog site
        assert!(update(&db, created.id, &input("x")).await.is_err());

        let mut bad = input.clone();
        bad.definition_id = "../x".into();
        assert!(bad.normalized().is_err());

        let mut private_feed = input("Private feed");
        private_feed.private = true;
        let feed = insert(&db, &private_feed, IndexerSource::Manual, None)
            .await
            .unwrap();
        assert!(feed.private);
    }

    #[test]
    fn api_key_reference_is_not_serialized() {
        let indexer = Indexer {
            id: 1,
            name: "x".into(),
            kind: "torznab".into(),
            url: "http://x".into(),
            api_key_ref: Some("indexer.1.api_key".into()),
            has_api_key: true,
            categories: vec![4050],
            priority: 25,
            enabled: true,
            trusted: false,
            source: IndexerSource::Manual,
            external_id: None,
            definition_id: None,
            settings: BTreeMap::new(),
            secret_fields: Vec::new(),
            private: false,
            created_at: 0,
            updated_at: 0,
        };
        let json = serde_json::to_string(&indexer).unwrap();
        assert!(!json.contains("indexer.1.api_key"));
        assert!(json.contains("\"hasApiKey\":true"));
    }
}
