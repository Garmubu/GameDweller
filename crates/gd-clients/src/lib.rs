//! Torrent client connectors behind a common trait (qBittorrent in version 0.1).

pub mod error;
pub mod qbittorrent;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub use error::{ClientError, ClientResult};
pub use qbittorrent::{QBittorrent, QBittorrentConfig};

/// What to add to the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentSource {
    /// Content of a `.torrent` file.
    File { name: String, bytes: Vec<u8> },
    /// Magnet link.
    Magnet(String),
}

/// Options used when adding a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOptions {
    pub category: String,
    pub tags: Vec<String>,
    /// Add the torrent without starting the transfer.
    pub stopped: bool,
    /// For magnets: start only to fetch the metadata, then stop automatically.
    pub stop_after_metadata: bool,
}

/// A file of a torrent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFile {
    pub index: usize,
    /// Path inside the torrent, with `/` separators.
    pub name: String,
    pub size: i64,
    pub progress: f64,
    pub priority: i64,
}

/// Simplified transfer state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferState {
    /// Waiting for the torrent metadata (magnet).
    Metadata,
    Queued,
    Checking,
    Downloading,
    Stalled,
    Paused,
    /// Download finished (the client may be seeding).
    Completed,
    Error,
    Unknown,
}

impl TransferState {
    pub fn as_str(self) -> &'static str {
        match self {
            TransferState::Metadata => "metadata",
            TransferState::Queued => "queued",
            TransferState::Checking => "checking",
            TransferState::Downloading => "downloading",
            TransferState::Stalled => "stalled",
            TransferState::Paused => "paused",
            TransferState::Completed => "completed",
            TransferState::Error => "error",
            TransferState::Unknown => "unknown",
        }
    }
}

/// State of a torrent in the client.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentStatus {
    pub hash: String,
    pub name: String,
    pub state: TransferState,
    /// State string reported by the client.
    pub raw_state: String,
    /// From 0 to 1.
    pub progress: f64,
    /// Bytes per second.
    pub download_speed: i64,
    pub eta_seconds: Option<i64>,
    /// Size of the selected files.
    pub size: i64,
    pub save_path: String,
    pub content_path: Option<String>,
    pub category: String,
}

/// Version information returned by a connection test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
    pub api_version: String,
}

/// Operations GameDweller needs from a torrent client.
#[async_trait]
pub trait TorrentClient: Send + Sync {
    /// Checks the connection and returns the client version.
    async fn test(&self) -> ClientResult<ClientInfo>;
    /// Creates the category if it does not exist.
    async fn ensure_category(&self, category: &str) -> ClientResult<()>;
    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()>;
    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>>;
    /// Sets the priority of files; 0 means "do not download".
    async fn set_file_priority(
        &self,
        hash: &str,
        indexes: &[usize],
        priority: u8,
    ) -> ClientResult<()>;
    async fn start(&self, hash: &str) -> ClientResult<()>;
    async fn stop(&self, hash: &str) -> ClientResult<()>;
    /// Status of the given torrents (missing torrents are absent from the result).
    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>>;
    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()>;
}
