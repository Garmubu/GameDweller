//! SQLite database access.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

use crate::error::CoreResult;

/// Versioned migrations, embedded at compile time from the `migrations/` directory.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Handle to the application database. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Opens (or creates) the database file and applies pending migrations.
    pub async fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;
        MIGRATOR.run(&pool).await?;
        Ok(Self { pool })
    }

    /// Opens a private in-memory database with the full schema. Used by tests.
    pub async fn in_memory() -> CoreResult<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        // Every connection to `:memory:` is a distinct database: keep exactly one alive.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        MIGRATOR.run(&pool).await?;
        Ok(Self { pool })
    }

    /// Underlying connection pool.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrations_create_every_table() {
        let db = Database::in_memory().await.unwrap();
        let tables: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             AND name NOT LIKE '_sqlx%' ORDER BY name",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        let names: Vec<String> = tables.into_iter().map(|(name,)| name).collect();
        assert_eq!(
            names,
            vec![
                "activity",
                "builtin_torrents",
                "cross_seed_backfill",
                "cross_seed_searches",
                "cross_seeds",
                "download_clients",
                "downloads",
                "game_updates",
                "games",
                "indexers",
                "installations",
                "installed_components",
                "metadata_cache",
                "protected_releases",
                "releases",
                "security_reports",
                "settings",
            ]
        );
    }

    /// Database with the schema of an older version (migrations up to `version`).
    pub(crate) async fn database_at_version(version: i64) -> Database {
        use sqlx::migrate::Migrate;
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await
            .unwrap();
        let mut connection = pool.acquire().await.unwrap();
        connection.ensure_migrations_table().await.unwrap();
        for migration in MIGRATOR.iter().filter(|m| m.version <= version) {
            connection.apply(migration).await.unwrap();
        }
        drop(connection);
        Database { pool }
    }

    #[tokio::test]
    async fn upgrade_from_version_0_4_reads_the_installed_versions() {
        use crate::components::{self, ComponentKind};
        use crate::games::{self, GameStatus};
        use crate::installations::{self, VersionSource};

        let db = database_at_version(11).await;
        for statement in [
            "INSERT INTO games (id, title, slug, status, status_detail, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'to_analyze', 'x', 0, 0), \
             (2, 'Braid', 'braid', 'installed', NULL, 0, 0), \
             (3, 'Celeste', 'celeste', 'downloading', NULL, 0, 0)",
            "INSERT INTO releases (id, game_id, guid, title, version, parsed, release_type, \
             created_at) VALUES (1, 1, 'g1', 'Hades.v1.2.Build.123-GRP', '1.2', \
             '{\"build\":\"123\"}', 'full', 0)",
            "INSERT INTO downloads (id, release_id, game_id, state, created_at, updated_at) \
             VALUES (1, 1, 1, 'completed', 0, 0)",
            "INSERT INTO installations (game_id, download_id, path, installed_at) \
             VALUES (1, 1, 'D:/Hades', 5), (2, NULL, 'D:/Braid', 6)",
        ] {
            sqlx::query(statement).execute(db.pool()).await.unwrap();
        }

        MIGRATOR.run(db.pool()).await.unwrap();

        // The version of the download, when it is still there.
        let hades = installations::get_for_game(&db, 1).await.unwrap().unwrap();
        assert_eq!(hades.version.as_deref(), Some("1.2"));
        assert_eq!(hades.build.as_deref(), Some("123"));
        assert_eq!(hades.version_source, Some(VersionSource::Release));
        let contents = components::list(&db, 1).await.unwrap();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0].kind, ComponentKind::Base);
        assert_eq!(contents[0].title, "Hades.v1.2.Build.123-GRP");
        assert_eq!(contents[0].download_id, Some(1));
        assert_eq!(contents[0].installed_at, 5);
        // Otherwise the version is not known.
        let braid = installations::get_for_game(&db, 2).await.unwrap().unwrap();
        assert!(!braid.game_version().is_known());
        assert_eq!(braid.version_source, None);
        let contents = components::list(&db, 2).await.unwrap();
        assert_eq!(contents[0].title, "Braid");
        // An installed game is shown as installed again.
        let status = async |id| games::get(&db, id).await.unwrap().status;
        assert_eq!(status(1).await, GameStatus::Installed);
        assert_eq!(status(3).await, GameStatus::Downloading);
    }

    #[tokio::test]
    async fn upgrade_from_version_0_1_keeps_the_qbittorrent_client() {
        let db = database_at_version(1).await;
        for statement in [
            "INSERT INTO games (id, title, slug, status, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'downloading', 0, 0)",
            "INSERT INTO releases (id, game_id, guid, title, created_at) \
             VALUES (1, 1, 'g1', 'Hades-GRP', 0)",
            "INSERT INTO download_clients (id, kind, url, credentials_ref, category, enabled, \
             created_at, updated_at) VALUES (1, 'qbittorrent', 'http://localhost:8080', \
             'download_client.1.credentials', 'gamedweller', 1, 0, 0)",
            "INSERT INTO downloads (id, release_id, game_id, client_id, client_hash, state, \
             created_at, updated_at) VALUES (1, 1, 1, 1, 'abc', 'downloading', 0, 0)",
        ] {
            sqlx::query(statement).execute(db.pool()).await.unwrap();
        }

        MIGRATOR.run(db.pool()).await.unwrap();

        let client = crate::download_clients::get_default(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(client.kind, "qbittorrent");
        assert_eq!(client.url, "http://localhost:8080");
        assert_eq!(
            client.credentials_ref.as_deref(),
            Some("download_client.1.credentials")
        );
        assert_eq!(client.username, None);
        assert_eq!(client.save_path, None);
        let link: (Option<i64>,) = sqlx::query_as("SELECT client_id FROM downloads WHERE id = 1")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(link.0, Some(1));
        // The other clients are accepted now.
        sqlx::query("UPDATE download_clients SET kind = 'deluge' WHERE id = 1")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(
            sqlx::query("UPDATE download_clients SET kind = 'rtorrent' WHERE id = 1")
                .execute(db.pool())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn upgrade_from_version_0_1_keeps_indexers_and_releases() {
        let db = database_at_version(1).await;
        sqlx::query(
            "INSERT INTO games (id, title, slug, status, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'wanted', 0, 0)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO indexers (id, name, kind, url, api_key_ref, source, external_id, created_at, updated_at) \
             VALUES (1, 'Jackett', 'torznab', 'http://localhost:9117/x/', 'indexer.1.api_key', 'manual', NULL, 0, 0), \
                    (2, 'From Prowlarr', 'torznab', 'http://localhost:9696/3/api', NULL, 'prowlarr', 3, 0, 0)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO releases (game_id, indexer_id, guid, title, created_at) \
             VALUES (1, 2, 'g1', 'Hades-GRP', 0), (1, NULL, 'g2', 'Hades.v2', 0)",
        )
        .execute(db.pool())
        .await
        .unwrap();

        MIGRATOR.run(db.pool()).await.unwrap();

        let indexers = crate::indexers::list(&db).await.unwrap();
        assert_eq!(indexers.len(), 2);
        let jackett = indexers.iter().find(|i| i.id == 1).unwrap();
        assert_eq!(jackett.kind, "torznab");
        assert_eq!(jackett.api_key_ref.as_deref(), Some("indexer.1.api_key"));
        assert!(!jackett.private);
        let imported = indexers.iter().find(|i| i.id == 2).unwrap();
        assert_eq!(imported.source, crate::indexers::IndexerSource::Prowlarr);
        assert_eq!(imported.external_id, Some(3));
        let links: Vec<(String, Option<i64>)> =
            sqlx::query_as("SELECT guid, indexer_id FROM releases ORDER BY guid")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(links, [("g1".to_owned(), Some(2)), ("g2".to_owned(), None)]);
        let problems: Vec<(String,)> =
            sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert!(problems.is_empty());
        // new indexers continue the numbering
        let next = sqlx::query_scalar::<_, i64>(
            "INSERT INTO indexers (name, kind, created_at, updated_at) VALUES ('x', 'cardigann', 0, 0) RETURNING id",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(next, 3);
    }

    #[tokio::test]
    async fn foreign_keys_are_enforced() {
        let db = Database::in_memory().await.unwrap();
        let result = sqlx::query(
            "INSERT INTO releases (game_id, guid, title, created_at) VALUES (999, 'g', 't', 0)",
        )
        .execute(db.pool())
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn upgrade_from_version_0_2_keeps_the_security_reports() {
        let db = database_at_version(5).await;
        for statement in [
            "INSERT INTO games (id, title, slug, status, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'tested', 0, 0)",
            "INSERT INTO releases (id, game_id, guid, title, created_at) \
             VALUES (1, 1, 'g1', 'Hades-GRP', 0)",
            "INSERT INTO downloads (id, release_id, game_id, state, created_at, updated_at) \
             VALUES (1, 1, 1, 'completed', 0, 0)",
            "INSERT INTO security_reports (id, download_id, kind, mode, verdict, started_at, \
             finished_at, detections, report) VALUES (7, 1, 'sandbox', 'sandboxie', \
             'nothing_detected', 1, 2, '[]', '{\"boxName\":\"GD_Test_7\"}')",
        ] {
            sqlx::query(statement).execute(db.pool()).await.unwrap();
        }

        MIGRATOR.run(db.pool()).await.unwrap();

        let report = crate::security_reports::get(&db, 7).await.unwrap();
        assert_eq!(report.verdict, "nothing_detected");
        assert_eq!(report.report["boxName"], "GD_Test_7");
        // New reports follow the old ones, and "incomplete" is accepted.
        let next = crate::security_reports::start(&db, 1, "sandbox", None)
            .await
            .unwrap();
        assert_eq!(next, 8);
        crate::security_reports::finish(
            &db,
            next,
            "incomplete",
            &serde_json::json!([]),
            &serde_json::json!({}),
        )
        .await
        .unwrap();
        // Deleting the download still deletes its reports.
        sqlx::query("DELETE FROM downloads WHERE id = 1")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(crate::security_reports::get(&db, 7).await.is_err());
    }

    #[tokio::test]
    async fn upgrade_from_version_0_2_labels_the_former_password_findings() {
        let db = database_at_version(6).await;
        for statement in [
            "INSERT INTO games (id, title, slug, status, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'downloading', 0, 0)",
            "INSERT INTO releases (id, game_id, guid, title, created_at) \
             VALUES (1, 1, 'g1', 'Hades-GRP', 0), (2, 1, 'g2', 'Hades-OTHER', 0)",
            r#"INSERT INTO downloads (id, release_id, game_id, state, file_findings, created_at,
             updated_at) VALUES (1, 1, 1, 'downloading', '[{"code":"password_archive",
             "severity":"high","params":{"path":"Hades/PASSWORD.txt"}},{"code":"few_files",
             "severity":"low","params":{}}]', 0, 0), (2, 2, 1, 'downloading', '[]', 0, 0)"#,
        ] {
            sqlx::query(statement).execute(db.pool()).await.unwrap();
        }

        MIGRATOR.run(db.pool()).await.unwrap();

        let flagged = crate::downloads::get(&db, 1).await.unwrap();
        assert_eq!(flagged.protection.as_deref(), Some("probable"));
        assert_eq!(flagged.password_note.as_deref(), Some("Hades/PASSWORD.txt"));
        assert_eq!(
            flagged.file_findings,
            serde_json::json!([{ "code": "few_files", "severity": "low", "params": {} }])
        );
        let other = crate::downloads::get(&db, 2).await.unwrap();
        assert_eq!(other.protection, None);
        let release = crate::releases::get(&db, 1).await.unwrap();
        assert_eq!(release.protection.as_deref(), Some("probable"));
        assert_eq!(crate::releases::get(&db, 2).await.unwrap().protection, None);
    }

    #[tokio::test]
    async fn upgrade_from_version_0_2_6_keeps_the_client_and_the_downloads() {
        let db = database_at_version(8).await;
        for statement in [
            "INSERT INTO games (id, title, slug, status, added_at, updated_at) \
             VALUES (1, 'Hades', 'hades', 'downloading', 0, 0)",
            "INSERT INTO releases (id, game_id, guid, title, created_at) \
             VALUES (1, 1, 'g1', 'Hades-GRP', 0)",
            "INSERT INTO download_clients (id, kind, url, username, category, save_path, enabled, \
             created_at, updated_at) VALUES (1, 'qbittorrent', 'http://localhost:8080', 'me', \
             'jeux', 'D:\\Torrents', 1, 0, 0)",
            "INSERT INTO downloads (id, release_id, game_id, client_id, client_hash, state, \
             created_at, updated_at) VALUES (1, 1, 1, 1, 'abc', 'downloading', 0, 0)",
        ] {
            sqlx::query(statement).execute(db.pool()).await.unwrap();
        }

        MIGRATOR.run(db.pool()).await.unwrap();

        let client = crate::download_clients::get_default(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(client.kind, "qbittorrent");
        assert_eq!(client.username.as_deref(), Some("me"));
        assert_eq!(client.save_path.as_deref(), Some("D:\\Torrents"));
        let download = crate::downloads::get(&db, 1).await.unwrap();
        assert_eq!(download.client_id, Some(1));
        assert!(!download.integrated && !download.installed);

        // choosing the integrated client keeps the former one for its downloads
        let input = crate::download_clients::ClientInput {
            kind: crate::download_clients::BUILTIN.into(),
            save_path: Some("D:\\Jeux".into()),
            ..Default::default()
        };
        let builtin = crate::download_clients::save_default(&db, &input)
            .await
            .unwrap();
        assert_ne!(builtin.id, 1);
        assert_eq!(builtin.builtin, Default::default());
        let chosen = crate::download_clients::get_default(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(chosen.id, builtin.id);
        assert!(!crate::download_clients::get(&db, 1).await.unwrap().enabled);
    }
}
