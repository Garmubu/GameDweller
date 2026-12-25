//! Persisted application settings.
//!
//! Settings are stored one key per row in the `settings` table, each value being JSON.
//! Missing keys fall back to their default value, so new settings never require a
//! migration.

use std::path::MAIN_SEPARATOR_STR;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::db::Database;
use crate::error::{CoreError, CoreResult};

/// User interface theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

/// User interface language: the five languages of cinearr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Fr,
    Es,
    It,
    De,
}

impl Language {
    /// Language matching an ISO 639-1 code (`fr`, `fr-FR`…), if it is one of the five.
    pub fn from_code(code: &str) -> Option<Self> {
        let primary = code
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Language::En),
            "fr" => Some(Language::Fr),
            "es" => Some(Language::Es),
            "it" => Some(Language::It),
            "de" => Some(Language::De),
            _ => None,
        }
    }
}

/// What happens to the torrent once its game is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AfterInstall {
    /// The torrent stays in the client (it keeps seeding).
    #[default]
    Keep,
    /// The torrent is removed from the client, the downloaded files are kept.
    RemoveTorrent,
    /// The torrent and its downloaded files are removed.
    RemoveTorrentAndFiles,
}

/// Shape of the game cards in the Library and Discover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CardLayout {
    /// Horizontal header image (460 × 215), available for almost every game.
    #[default]
    Landscape,
    /// Vertical library cover (600 × 900).
    Portrait,
}

/// Translates a path reported by a torrent client running on another machine (or in a
/// container) into a local path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PathMapping {
    /// Path as seen by the torrent client (`/downloads`).
    pub remote: String,
    /// Same folder on this computer (`D:\Torrents`).
    pub local: String,
}

/// Applies the first mapping whose remote path starts `path`; the rest of the path takes
/// the separator of this system.
pub fn map_local_path(path: &str, mappings: &[PathMapping]) -> String {
    for mapping in mappings {
        let remote = mapping.remote.trim();
        if remote.is_empty() || mapping.local.trim().is_empty() {
            continue;
        }
        if let Some(rest) = path.strip_prefix(remote) {
            // The remote path must end on a folder boundary.
            if !(rest.is_empty() || rest.starts_with(['/', '\\']) || remote.ends_with(['/', '\\']))
            {
                continue;
            }
            let local = mapping.local.trim().trim_end_matches(['/', '\\']);
            let rest = rest
                .trim_start_matches(['/', '\\'])
                .replace(['/', '\\'], MAIN_SEPARATOR_STR);
            return if rest.is_empty() {
                local.to_owned()
            } else {
                format!("{local}{MAIN_SEPARATOR_STR}{rest}")
            };
        }
    }
    path.to_owned()
}

/// Sharing the downloads on other trackers (off by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CrossSeedSettings {
    pub enabled: bool,
    /// Indexers searched; none until the user ticks them.
    pub indexers: Vec<i64>,
    /// Also search the downloads made before.
    pub backfill: bool,
}

/// All user-editable settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// Root folder for game installations. `None` means the default folder.
    pub library_dir: Option<String>,
    pub language: Language,
    pub theme: Theme,
    /// Check for a new GameDweller version at startup.
    pub check_updates_on_startup: bool,
    /// Allow installing a download that has not been tested in the sandbox.
    pub allow_install_without_test: bool,
    /// Maximum duration of the installation phase of a sandbox test, in seconds.
    pub sandbox_install_timeout_secs: u64,
    /// Duration of the game execution phase of a sandbox test, in seconds.
    pub sandbox_run_secs: u64,
    /// Duration of the idle observation phase of a sandbox test, in seconds.
    pub sandbox_idle_secs: u64,
    /// Space left free on the disk by an installation or an extraction, in MB. 0: only check
    /// that the files fit.
    pub min_free_space_mb: u64,
    /// What happens to the torrent once its game is installed.
    pub after_install: AfterInstall,
    /// Paths of a torrent client running on another machine.
    pub path_mappings: Vec<PathMapping>,
    /// The first-launch assistant was completed (or skipped by an installation of 0.1.0
    /// that was already configured).
    pub setup_completed: bool,
    /// Shape of the game cards (landscape, also for installations updated from 0.2.x).
    pub game_card_layout: CardLayout,
    /// Search results that are password-protected archives are hidden.
    pub hide_protected_releases: bool,
    pub cross_seed: CrossSeedSettings,
    /// Search the updates of the installed games, once a week for each.
    pub check_game_updates: bool,
    /// List the games with sexual content in Discover.
    pub show_sexual_content: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            library_dir: None,
            language: Language::En,
            theme: Theme::Dark,
            check_updates_on_startup: true,
            allow_install_without_test: false,
            sandbox_install_timeout_secs: 15 * 60,
            sandbox_run_secs: 3 * 60,
            sandbox_idle_secs: 2 * 60,
            min_free_space_mb: 100,
            after_install: AfterInstall::Keep,
            path_mappings: Vec::new(),
            setup_completed: false,
            game_card_layout: CardLayout::Landscape,
            hide_protected_releases: false,
            cross_seed: CrossSeedSettings::default(),
            check_game_updates: true,
            show_sexual_content: false,
        }
    }
}

impl AppSettings {
    /// Rejects values that would make the application misbehave.
    pub fn validate(&self) -> CoreResult<()> {
        let bounded = |name: &str, value: u64, min: u64, max: u64| {
            if value < min || value > max {
                Err(CoreError::Invalid(format!(
                    "{name} must be between {min} and {max} seconds"
                )))
            } else {
                Ok(())
            }
        };
        bounded(
            "sandboxInstallTimeoutSecs",
            self.sandbox_install_timeout_secs,
            60,
            4 * 3600,
        )?;
        bounded("sandboxRunSecs", self.sandbox_run_secs, 10, 3600)?;
        bounded("sandboxIdleSecs", self.sandbox_idle_secs, 0, 3600)?;
        if let Some(dir) = &self.library_dir
            && dir.trim().is_empty()
        {
            return Err(CoreError::Invalid("libraryDir must not be empty".into()));
        }
        if self.min_free_space_mb > 10 * 1024 * 1024 {
            return Err(CoreError::Invalid(
                "minFreeSpaceMb must be at most 10485760 (10 TB)".into(),
            ));
        }
        if self
            .path_mappings
            .iter()
            .any(|m| m.remote.trim().is_empty() || m.local.trim().is_empty())
        {
            return Err(CoreError::Invalid(
                "a path mapping needs a remote and a local path".into(),
            ));
        }
        Ok(())
    }
}

/// Loads the settings, using defaults for missing or unreadable keys.
pub async fn load(db: &Database) -> CoreResult<AppSettings> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(db.pool())
        .await?;
    let mut map = match serde_json::to_value(AppSettings::default())? {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    for (key, raw) in rows {
        match serde_json::from_str::<Value>(&raw) {
            Ok(value) if map.contains_key(&key) => {
                map.insert(key, value);
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%key, %error, "ignoring unreadable setting"),
        }
    }
    match serde_json::from_value(Value::Object(map)) {
        Ok(settings) => Ok(settings),
        Err(error) => {
            tracing::warn!(%error, "stored settings are invalid, using defaults");
            Ok(AppSettings::default())
        }
    }
}

/// Whether a setting was ever saved (the first launch has none).
pub async fn is_stored(db: &Database, key: &str) -> CoreResult<bool> {
    let row: Option<(String,)> = sqlx::query_as("SELECT key FROM settings WHERE key = ?1")
        .bind(key)
        .fetch_optional(db.pool())
        .await?;
    Ok(row.is_some())
}

/// Whether the assistant can be skipped on the first launch of this version: an installation
/// of 0.1.0 that already has a torrent client or an indexer.
pub async fn already_configured(db: &Database) -> CoreResult<bool> {
    let (clients, indexers): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM download_clients), (SELECT COUNT(*) FROM indexers)",
    )
    .fetch_one(db.pool())
    .await?;
    Ok(clients > 0 || indexers > 0)
}

/// Validates then persists every setting.
pub async fn save(db: &Database, settings: &AppSettings) -> CoreResult<()> {
    settings.validate()?;
    let Value::Object(map) = serde_json::to_value(settings)? else {
        return Err(CoreError::Invalid(
            "settings must serialize to an object".into(),
        ));
    };
    let mut tx = db.pool().begin().await?;
    for (key, value) in map {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(&key)
        .bind(value.to_string())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn defaults_when_empty() {
        let db = Database::in_memory().await.unwrap();
        let settings = load(&db).await.unwrap();
        assert_eq!(settings, AppSettings::default());
        assert_eq!(settings.language, Language::En);
        assert!(!is_stored(&db, "language").await.unwrap());
        assert!(!settings.allow_install_without_test);
        assert!(!settings.show_sexual_content);
    }

    #[test]
    fn languages_from_codes() {
        assert_eq!(Language::from_code("fr-FR"), Some(Language::Fr));
        assert_eq!(Language::from_code("de"), Some(Language::De));
        assert_eq!(Language::from_code("es_MX"), Some(Language::Es));
        assert_eq!(Language::from_code("IT"), Some(Language::It));
        assert_eq!(Language::from_code("en-GB"), Some(Language::En));
        assert_eq!(Language::from_code("ja-JP"), None);
        assert_eq!(Language::from_code(""), None);
        let json = serde_json::to_string(&Language::De).unwrap();
        assert_eq!(json, "\"de\"");
    }

    #[test]
    fn path_mappings_translate_client_paths() {
        let local = |parts: &[&str]| parts.join(MAIN_SEPARATOR_STR);
        let mappings = [
            PathMapping {
                remote: "/downloads".into(),
                local: "D:\\Torrents\\".into(),
            },
            PathMapping {
                remote: "\\\\nas\\share\\".into(),
                local: "Z:".into(),
            },
        ];
        assert_eq!(
            map_local_path("/downloads/Game/setup.exe", &mappings),
            local(&["D:\\Torrents", "Game", "setup.exe"])
        );
        assert_eq!(map_local_path("/downloads", &mappings), "D:\\Torrents");
        assert_eq!(
            map_local_path("\\\\nas\\share\\Game", &mappings),
            local(&["Z:", "Game"])
        );
        // Not on a folder boundary, or not mapped: unchanged.
        assert_eq!(
            map_local_path("/downloads2/Game", &mappings),
            "/downloads2/Game"
        );
        assert_eq!(map_local_path("C:\\Games", &mappings), "C:\\Games");
        assert_eq!(map_local_path("/downloads/x", &[]), "/downloads/x");
    }

    #[tokio::test]
    async fn save_then_load_round_trip() {
        let db = Database::in_memory().await.unwrap();
        let settings = AppSettings {
            library_dir: Some("D:\\Games".into()),
            language: Language::En,
            theme: Theme::Light,
            sandbox_run_secs: 60,
            min_free_space_mb: 2048,
            after_install: AfterInstall::RemoveTorrentAndFiles,
            path_mappings: vec![PathMapping {
                remote: "/downloads".into(),
                local: "D:\\Torrents".into(),
            }],
            ..AppSettings::default()
        };
        save(&db, &settings).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), settings);
        assert!(is_stored(&db, "language").await.unwrap());
    }

    #[tokio::test]
    async fn cards_are_landscape_after_an_update() {
        // Settings saved by 0.2.x have no card layout.
        let db = Database::in_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('theme', '\"light\"')")
            .execute(db.pool())
            .await
            .unwrap();
        let settings = load(&db).await.unwrap();
        assert_eq!(settings.game_card_layout, CardLayout::Landscape);
        assert_eq!(settings.theme, Theme::Light);
        let portrait = AppSettings {
            game_card_layout: CardLayout::Portrait,
            ..settings
        };
        save(&db, &portrait).await.unwrap();
        assert_eq!(
            load(&db).await.unwrap().game_card_layout,
            CardLayout::Portrait
        );
    }

    #[tokio::test]
    async fn configured_installations_skip_the_assistant() {
        let db = Database::in_memory().await.unwrap();
        assert!(!already_configured(&db).await.unwrap());
        sqlx::query(
            "INSERT INTO indexers (name, kind, url, created_at, updated_at) \
             VALUES ('Jackett', 'torznab', 'http://localhost:9117/api', 0, 0)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert!(already_configured(&db).await.unwrap());

        let db = Database::in_memory().await.unwrap();
        crate::download_clients::save_default(
            &db,
            &crate::download_clients::ClientInput {
                kind: "qbittorrent".into(),
                url: "http://localhost:8080".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(already_configured(&db).await.unwrap());
    }

    #[tokio::test]
    async fn invalid_values_are_rejected() {
        let db = Database::in_memory().await.unwrap();
        let settings = AppSettings {
            sandbox_run_secs: 1,
            ..AppSettings::default()
        };
        assert!(matches!(
            save(&db, &settings).await,
            Err(CoreError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn unknown_and_corrupted_keys_are_ignored() {
        let db = Database::in_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('obsolete', '1'), ('theme', '{')")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(load(&db).await.unwrap(), AppSettings::default());
    }

    #[tokio::test]
    async fn prowlarr_url_of_version_0_1_is_ignored() {
        let db = Database::in_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('prowlarrUrl', '\"http://localhost:9696\"'), \
             ('language', '\"en\"')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let settings = load(&db).await.unwrap();
        assert_eq!(settings.language, Language::En);
    }
}
