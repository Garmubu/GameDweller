//! Releases known to be password-protected archives. The label "Protected" is shown again
//! as soon as such a release appears in a search: same info hash, or same title on the
//! same indexer.

use crate::db::Database;
use crate::error::CoreResult;
use crate::time::now_ms;

/// How sure GameDweller is that a release is a password-protected archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protection {
    /// Release name, or password note beside an archive.
    Probable,
    /// Encrypted archive found by the static analysis.
    Confirmed,
}

impl Protection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Probable => "probable",
            Self::Confirmed => "confirmed",
        }
    }
}

/// What revealed the protection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A password note beside an archive in the file list of the torrent.
    Note,
    /// An encrypted archive found by the static analysis.
    Archive,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Archive => "archive",
        }
    }

    fn protection(text: &str) -> Protection {
        if text == "archive" {
            Protection::Confirmed
        } else {
            Protection::Probable
        }
    }
}

/// Title compared between searches: letters and digits only, lower case.
pub fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A release known to be protected.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct KnownRelease {
    pub id: i64,
    pub info_hash: Option<String>,
    pub title_key: String,
    pub indexer_id: Option<i64>,
    pub source: String,
}

impl KnownRelease {
    fn matches(&self, info_hash: Option<&str>, title_key: &str, indexer_id: Option<i64>) -> bool {
        match (&self.info_hash, info_hash) {
            (Some(known), Some(hash)) if known.eq_ignore_ascii_case(hash) => true,
            _ => {
                !title_key.is_empty()
                    && self.title_key == title_key
                    && self.indexer_id.is_some()
                    && self.indexer_id == indexer_id
            }
        }
    }
}

/// Records a protected release (the most certain source is kept).
pub async fn record(
    db: &Database,
    info_hash: Option<&str>,
    title: &str,
    indexer_id: Option<i64>,
    source: Source,
) -> CoreResult<()> {
    let key = title_key(title);
    let hash = info_hash.map(str::to_lowercase);
    let known = list(db).await?;
    if let Some(existing) = known
        .iter()
        .find(|known| known.matches(hash.as_deref(), &key, indexer_id))
    {
        if existing.source == Source::Archive.as_str() || source == Source::Note {
            return Ok(());
        }
        sqlx::query("UPDATE protected_releases SET source = ?1, detected_at = ?2 WHERE id = ?3")
            .bind(source.as_str())
            .bind(now_ms())
            .bind(existing.id)
            .execute(db.pool())
            .await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO protected_releases (info_hash, title_key, indexer_id, source, detected_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(hash)
    .bind(key)
    .bind(indexer_id)
    .bind(source.as_str())
    .bind(now_ms())
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Every known protected release (a short list).
pub async fn list(db: &Database) -> CoreResult<Vec<KnownRelease>> {
    Ok(sqlx::query_as(
        "SELECT id, info_hash, title_key, indexer_id, source FROM protected_releases",
    )
    .fetch_all(db.pool())
    .await?)
}

/// Protection of a release from the known ones.
pub fn protection_of(
    known: &[KnownRelease],
    info_hash: Option<&str>,
    title: &str,
    indexer_id: Option<i64>,
) -> Option<Protection> {
    let key = title_key(title);
    known
        .iter()
        .filter(|release| release.matches(info_hash, &key, indexer_id))
        .map(|release| Source::protection(&release.source))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn known_releases_are_found_again() {
        let db = Database::in_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO indexers (id, name, kind, url, source, created_at, updated_at) \
             VALUES (1, 'Site', 'torznab', 'http://x/', 'manual', 0, 0)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        record(&db, Some("ABCDEF"), "Game [Repack]", Some(1), Source::Note)
            .await
            .unwrap();
        let known = list(&db).await.unwrap();
        assert_eq!(
            protection_of(&known, Some("abcdef"), "Other name", None),
            Some(Protection::Probable)
        );
        // Without info hash: same title on the same indexer only.
        assert_eq!(
            protection_of(&known, None, "game repack", Some(1)),
            Some(Protection::Probable)
        );
        assert_eq!(protection_of(&known, None, "game repack", Some(2)), None);
        assert_eq!(protection_of(&known, None, "Another game", Some(1)), None);

        // The static analysis confirms it; a later note does not lower it.
        record(
            &db,
            Some("abcdef"),
            "Game [Repack]",
            Some(1),
            Source::Archive,
        )
        .await
        .unwrap();
        record(&db, Some("abcdef"), "Game [Repack]", Some(1), Source::Note)
            .await
            .unwrap();
        let known = list(&db).await.unwrap();
        assert_eq!(known.len(), 1);
        assert_eq!(
            protection_of(&known, Some("ABCDEF"), "x", None),
            Some(Protection::Confirmed)
        );
    }

    #[test]
    fn titles_are_compared_loosely() {
        assert_eq!(
            title_key("Hollow.Knight v1.5 [Password]"),
            "hollowknightv15password"
        );
        assert!(Protection::Probable < Protection::Confirmed);
    }
}
