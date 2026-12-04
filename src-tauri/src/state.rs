//! Application state shared by every command.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gd_core::Database;
use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::secrets::{KeyringStore, SharedSecretStore};
use gd_core::settings::{self, AppSettings};
use tauri::{AppHandle, Manager};
use tokio::sync::RwLock;

use crate::error::StartupError;

/// File name of the SQLite database inside the application data folder.
const DATABASE_FILE: &str = "gamedweller.db";

pub struct AppState {
    pub app: AppHandle,
    pub db: Database,
    #[allow(dead_code)] // Used by the metadata, indexer and client commands (M1+).
    pub secrets: SharedSecretStore,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub settings: RwLock<AppSettings>,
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
        Ok(Self {
            app,
            db,
            secrets: Arc::new(KeyringStore),
            data_dir: data_dir.to_path_buf(),
            log_dir: log_dir.to_path_buf(),
            settings: RwLock::new(settings),
        })
    }
}
