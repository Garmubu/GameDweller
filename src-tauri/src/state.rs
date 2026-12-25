//! Application state shared by every command.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gd_core::Database;
use gd_core::activity::{self, ActivityKind, NewActivity};
use gd_core::secrets::{KeyringStore, SharedSecretStore};
use gd_core::settings::{self, AppSettings, Language};
use gd_metadata::{MetadataLanguage, MetadataService, SexualContent};
use tauri::AppHandle;
use tokio::sync::RwLock;

use crate::error::StartupError;

/// The activity log keeps the last 180 days.
const ACTIVITY_RETENTION_MS: i64 = 180 * 24 * 3600 * 1000;
/// Metadata expired for more than 30 days is removed at startup (until then it is shown
/// when the sources cannot be reached).
const CACHE_GRACE_MS: i64 = 30 * 24 * 3600 * 1000;

/// File name of the SQLite database inside the application data folder.
const DATABASE_FILE: &str = "gamedweller.db";

pub struct AppState {
    pub app: AppHandle,
    pub db: Database,
    pub secrets: SharedSecretStore,
    /// HTTP client for indexers.
    pub http: gd_indexers::reqwest::Client,
    /// HTTP client for `.torrent` downloads (redirects followed by hand).
    pub download_http: gd_indexers::reqwest::Client,
    /// Catalog of indexer definitions (Prowlarr project server and custom definitions).
    pub catalog: gd_indexers::catalog::Repository,
    /// Catalog sites opened with their session.
    pub cardigann: crate::indexing::CardigannCache,
    /// Indexers paused after failures in a row.
    pub backoff: gd_indexers::backoff::Backoff,
    /// Connected torrent client.
    pub clients: crate::torrent::ClientCache,
    /// Pace of the searches made without the user waiting.
    pub background: crate::background::BackgroundSearches,
    /// Updates of the installed games being searched.
    pub updates: crate::updates::UpdateSearches,
    /// Downloads shared on other trackers.
    pub cross_seeding: crate::crossseed::CrossSeeding,
    /// Serialises the static analyses.
    pub analysis_lock: tokio::sync::Mutex<()>,
    /// Installations in progress.
    pub installs: crate::installation::InstallJobs,
    /// Serialises the installations (installers often share system resources).
    pub install_lock: tokio::sync::Mutex<()>,
    /// Games started from GameDweller and still running.
    pub running: crate::launcher::RunningGames,
    /// Isolated tests, run one at a time.
    pub tests: crate::testing::TestQueue,
    /// Analysis of the games folder.
    pub scanner: crate::scan::Scanner,
    /// Component of Windows being installed.
    pub prerequisites: crate::prerequisites::PrerequisiteInstall,
    /// The bundled Sandboxie installer is running.
    pub sandboxie_installing: std::sync::atomic::AtomicBool,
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
        let mut settings = settings::load(&db).await?;
        // First launch: the language of Windows when it is one of the five, otherwise English.
        let new_language = !settings::is_stored(&db, "language").await?;
        if new_language {
            settings.language = crate::locale::system_language().unwrap_or(Language::En);
        }
        // First launch of 0.2: the assistant is skipped when 0.1 was already configured.
        let new_setup = !settings::is_stored(&db, "setupCompleted").await?;
        if new_setup {
            settings.setup_completed = settings::already_configured(&db).await?;
        }
        if (new_language || new_setup)
            && let Err(error) = settings::save(&db, &settings).await
        {
            tracing::warn!(%error, "cannot save the initial settings");
        }
        let interrupted = gd_core::security_reports::fail_interrupted(&db).await?;
        let now = gd_core::time::now_ms();
        if let Err(error) = activity::prune_before(&db, now - ACTIVITY_RETENTION_MS).await {
            tracing::warn!(%error, "could not prune the activity log");
        }
        // Expired metadata still serves offline; entries expired long ago are removed.
        if let Err(error) =
            gd_core::metadata_cache::purge_expired_before(&db, now - CACHE_GRACE_MS).await
        {
            tracing::warn!(%error, "could not purge the metadata cache");
        }
        if interrupted > 0 {
            tracing::warn!(interrupted, "analyses interrupted by the previous shutdown");
        }
        // Landscape cards (0.2.3): Steam games added before get their header image.
        match gd_core::games::fill_landscapes(&db, gd_metadata::steam::header_url).await {
            Ok(0) => {}
            Ok(filled) => tracing::info!(filled, "landscape images added to the library"),
            Err(error) => tracing::warn!(%error, "cannot add the landscape images"),
        }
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
        let download_http = gd_indexers::download::no_redirect_client()
            .map_err(|e| StartupError::Service(e.to_string()))?;
        let catalog = gd_indexers::catalog::Repository::new(data_dir)
            .map_err(|e| StartupError::Service(e.to_string()))?;
        // The Prowlarr synchronisation of version 0.1 is gone: forget its API key.
        if let Err(error) = secrets.delete(gd_core::secrets::names::PROWLARR_API_KEY) {
            tracing::debug!(%error, "no Prowlarr key to delete");
        }
        Ok(Self {
            app,
            db,
            secrets,
            http,
            download_http,
            catalog,
            cardigann: crate::indexing::CardigannCache::default(),
            backoff: gd_indexers::backoff::Backoff::new(),
            clients: crate::torrent::ClientCache::default(),
            background: crate::background::BackgroundSearches::default(),
            updates: crate::updates::UpdateSearches::default(),
            cross_seeding: crate::crossseed::CrossSeeding::default(),
            analysis_lock: tokio::sync::Mutex::new(()),
            installs: crate::installation::InstallJobs::default(),
            install_lock: tokio::sync::Mutex::new(()),
            running: crate::launcher::RunningGames::default(),
            prerequisites: crate::prerequisites::PrerequisiteInstall::default(),
            sandboxie_installing: std::sync::atomic::AtomicBool::new(false),
            tests: crate::testing::TestQueue::default(),
            scanner: crate::scan::Scanner::default(),
            data_dir: data_dir.to_path_buf(),
            log_dir: log_dir.to_path_buf(),
            settings: RwLock::new(settings),
            metadata,
        })
    }

    /// Root folder of the installations (setting or default folder).
    pub async fn library_dir(&self) -> crate::error::CommandResult<PathBuf> {
        match self.settings.read().await.library_dir.clone() {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => crate::commands::app::default_library_dir(&self.app),
        }
    }

    /// Language used for game metadata, following the interface language.
    pub async fn metadata_language(&self) -> MetadataLanguage {
        match self.settings.read().await.language {
            Language::En => MetadataLanguage::English,
            Language::Fr => MetadataLanguage::French,
            Language::Es => MetadataLanguage::Spanish,
            Language::It => MetadataLanguage::Italian,
            Language::De => MetadataLanguage::German,
        }
    }

    /// Whether the games with sexual content are listed, as chosen in Settings › Games.
    pub async fn sexual_content(&self) -> SexualContent {
        if self.settings.read().await.show_sexual_content {
            SexualContent::Shown
        } else {
            SexualContent::Hidden
        }
    }
}
