//! Application state shared by every command.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gd_core::Database;
use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::secrets::{KeyringStore, SharedSecretStore};
use gd_core::settings::{self, AppSettings, Language};
use gd_metadata::{MetadataLanguage, MetadataService};
use tauri::AppHandle;
use tokio::sync::RwLock;

use crate::error::StartupError;

/// File name of the SQLite database inside the application data folder.
const DATABASE_FILE: &str = "gamedweller.db";

pub struct AppState {
    pub app: AppHandle,
    pub db: Database,
    pub secrets: SharedSecretStore,
    /// HTTP client for indexers and torrent clients.
    pub http: gd_indexers::reqwest::Client,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub settings: RwLock<AppSettings>,
    pub metadata: MetadataService,
}

impl AppState {
    pub async fn initialize(
        app: AppHandle,
        data_dir: &Path,
        log_dir: &Path,
    ) -> Result<Self, StartupError> {
        std::fs::create_dir_all(data_dir)?;
        let db = Database::open(&data_dir.join(DATABASE_FILE)).await?;
        let settings = settings::load(&db).await?;
        activity::record_quietly(
            &db,
            NewActivity::new(ActivityKind::AppStarted, "GameDweller started")
                .data(serde_json::json!({ "version": app.package_info().version.to_string() })),
        )
        .await;
        let secrets: SharedSecretStore = Arc::new(KeyringStore);
        let metadata = MetadataService::new(db.clone(), secrets.clone())
            .map_err(|e| StartupError::Service(e.to_string()))?;
        let http = gd_indexers::http_client().map_err(|e| StartupError::Service(e.to_string()))?;
        Ok(Self {
            app,
            db,
            secrets,
            http,
            data_dir: data_dir.to_path_buf(),
            log_dir: log_dir.to_path_buf(),
            settings: RwLock::new(settings),
            metadata,
        })
    }

    /// Language used for game metadata, following the interface language.
    pub async fn metadata_language(&self) -> MetadataLanguage {
        match self.settings.read().await.language {
            Language::Fr => MetadataLanguage::French,
            Language::En => MetadataLanguage::English,
        }
    }
}
