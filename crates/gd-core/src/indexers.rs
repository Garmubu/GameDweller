//! Indexers configured by the user (Torznab endpoints, possibly imported from Prowlarr).

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// Torznab category "PC/Games".
pub const DEFAULT_CATEGORY: i64 = 4050;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexerSource {
    /// Added by hand.
    Manual,
    /// Imported from Prowlarr.
    Prowlarr,
}

impl IndexerSource {
    pub fn as_str(self) -> &'static str {
        match self {
            IndexerSource::Manual => "manual",
            IndexerSource::Prowlarr => "prowlarr",
        }
    }
}

/// A configured indexer. The API key itself is never part of this structure.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Indexer {
    pub id: i64,
    pub name: String,
    /// Always `torznab` in version 0.1.
    pub kind: String,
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
    pub created_at: i64,
    pub updated_at: i64,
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
            source: if row.source == "prowlarr" {
                IndexerSource::Prowlarr
            } else {
                IndexerSource::Manual
            },
            external_id: row.external_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

const COLUMNS: &str = "id, name, kind, url, api_key_ref, categories, priority, enabled, trusted, \
     source, external_id, created_at, updated_at";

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
        let mut categories: Vec<i64> = self
            .categories
            .iter()
            .copied()
            .filter(|category| *category > 0)
            .collect();
        categories.sort_unstable();
        categories.dedup();
        if categories.is_empty() {
            categories.push(DEFAULT_CATEGORY);
        }
        Ok(IndexerInput {
            name,
            url,
            categories,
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
         external_id, created_at, updated_at) \
         VALUES (?1, 'torznab', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9) RETURNING id",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
    .bind(source.as_str())
    .bind(external_id)
    .bind(now)
    .fetch_one(db.pool())
    .await?;
    get(db, id).await
}

pub async fn update(db: &Database, id: i64, input: &IndexerInput) -> CoreResult<Indexer> {
    let input = input.normalized()?;
    let result = sqlx::query(
        "UPDATE indexers SET name = ?1, url = ?2, categories = ?3, priority = ?4, enabled = ?5, \
         trusted = ?6, updated_at = ?7 WHERE id = ?8",
    )
    .bind(&input.name)
    .bind(&input.url)
    .bind(serde_json::to_string(&input.categories)?)
    .bind(input.priority)
    .bind(input.enabled)
    .bind(input.trusted)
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
            created_at: 0,
            updated_at: 0,
        };
        let json = serde_json::to_string(&indexer).unwrap();
        assert!(!json.contains("indexer.1.api_key"));
        assert!(json.contains("\"hasApiKey\":true"));
    }
}
