//! Torrent client connectors behind a common trait: qBittorrent, Transmission, Deluge and
//! µTorrent (the four clients of cinearr, themselves ports of Radarr's download clients).
//! The fifth client, integrated to GameDweller, implements the same trait in `gd-torrent`.

pub mod deluge;
pub mod error;
mod http;
pub mod qbittorrent;
mod seed;
#[cfg(test)]
mod test_server;
pub mod transmission;
pub mod utorrent;

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub use deluge::Deluge;
pub use error::{ClientError, ClientResult};
pub use http::join_remote;
pub use qbittorrent::{QBittorrent, QBittorrentConfig};
pub use seed::{SEED_CATEGORY, SeedRequest};
pub use transmission::Transmission;
pub use utorrent::UTorrent;

/// Supported torrent clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ClientKind {
    #[default]
    #[serde(rename = "qbittorrent")]
    QBittorrent,
    #[serde(rename = "transmission")]
    Transmission,
    #[serde(rename = "deluge")]
    Deluge,
    #[serde(rename = "utorrent")]
    UTorrent,
    /// The integrated client, in beta.
    #[serde(rename = "builtin")]
    Builtin,
}

impl ClientKind {
    pub const ALL: [ClientKind; 5] = [
        ClientKind::QBittorrent,
        ClientKind::Transmission,
        ClientKind::Deluge,
        ClientKind::UTorrent,
        ClientKind::Builtin,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ClientKind::QBittorrent => "qbittorrent",
            ClientKind::Transmission => "transmission",
            ClientKind::Deluge => "deluge",
            ClientKind::UTorrent => "utorrent",
            ClientKind::Builtin => "builtin",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// Description shown in the interface.
    pub fn description(self) -> ClientDescription {
        match self {
            ClientKind::QBittorrent => ClientDescription {
                kind: self,
                name: "qBittorrent",
                default_url: "http://127.0.0.1:8080",
                username: UsernameMode::Required,
                save_path: true,
                stops_after_metadata: true,
            },
            ClientKind::Transmission => ClientDescription {
                kind: self,
                name: "Transmission",
                default_url: "http://127.0.0.1:9091",
                username: UsernameMode::Optional,
                save_path: true,
                stops_after_metadata: false,
            },
            ClientKind::Deluge => ClientDescription {
                kind: self,
                name: "Deluge",
                default_url: "http://127.0.0.1:8112",
                username: UsernameMode::None,
                save_path: true,
                stops_after_metadata: false,
            },
            ClientKind::UTorrent => ClientDescription {
                kind: self,
                name: "µTorrent",
                default_url: "http://127.0.0.1:8080",
                username: UsernameMode::Required,
                save_path: false,
                stops_after_metadata: false,
            },
            // No address and no account: its settings are its own.
            ClientKind::Builtin => ClientDescription {
                kind: self,
                name: "Intégré",
                default_url: "",
                username: UsernameMode::None,
                save_path: true,
                stops_after_metadata: true,
            },
        }
    }
}

/// Whether a client asks for a user name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsernameMode {
    Required,
    Optional,
    /// Password only (Deluge web interface).
    None,
}

/// A supported client, for the interface. The help text is translated by the interface
/// (`settings.client.help.<kind>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientDescription {
    pub kind: ClientKind,
    pub name: &'static str,
    pub default_url: &'static str,
    pub username: UsernameMode,
    /// The client honours a download folder given by GameDweller.
    pub save_path: bool,
    /// The client stops a magnet by itself once its metadata is received. Otherwise the
    /// transfer starts and GameDweller stops it as soon as the file list is known.
    pub stops_after_metadata: bool,
}

/// The clients, most used first.
pub fn clients() -> Vec<ClientDescription> {
    ClientKind::ALL
        .into_iter()
        .map(ClientKind::description)
        .collect()
}

/// Everything needed to reach a client.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientConfig {
    pub kind: ClientKind,
    /// Web interface address, e.g. `http://127.0.0.1:8080`.
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    /// Category (qBittorrent), label (Transmission 4, Deluge with the Label plugin,
    /// µTorrent) or sub-folder (older Transmission).
    pub category: String,
    /// Download folder given to the client, when it honours one.
    pub save_path: Option<String>,
}

/// Builds the connector of the configured client.
pub fn connect(config: ClientConfig) -> ClientResult<Arc<dyn TorrentClient>> {
    let client: Arc<dyn TorrentClient> = match config.kind {
        ClientKind::QBittorrent => Arc::new(QBittorrent::new(QBittorrentConfig {
            url: config.url,
            username: config.username,
            password: config.password,
            save_path: config.save_path,
        })?),
        ClientKind::Transmission => Arc::new(Transmission::new(config)?),
        ClientKind::Deluge => Arc::new(Deluge::new(config)?),
        ClientKind::UTorrent => Arc::new(UTorrent::new(config)?),
        ClientKind::Builtin => {
            return Err(ClientError::Invalid(
                "the integrated client is built by the application".into(),
            ));
        }
    };
    Ok(client)
}

/// What a connector can do by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// A magnet can be stopped by the client as soon as its metadata is received.
    pub stop_after_metadata: bool,
    /// A torrent can be added without starting (otherwise it is stopped right after).
    pub add_stopped: bool,
}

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
    /// For magnets: start only to fetch the metadata, then stop automatically (when the
    /// client cannot, the transfer starts and the caller stops it once the files are known).
    pub stop_after_metadata: bool,
    /// Info hash of the torrent, known in advance (lower case hexadecimal).
    pub info_hash: Option<String>,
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
    /// Uploaded / downloaded, when the client tells it.
    pub ratio: Option<f64>,
    /// Stopped or paused: it neither downloads nor shares.
    pub stopped: bool,
}

/// Version information returned by a connection test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
    pub api_version: String,
    /// Codes of the warnings found by the test (`deluge_label_plugin`…), translated by the
    /// interface.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Operations GameDweller needs from a torrent client.
#[async_trait]
pub trait TorrentClient: Send + Sync {
    /// What the connector can do by itself.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stop_after_metadata: true,
            add_stopped: true,
        }
    }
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
    /// Whether the client can share files already there (cross-seed). µTorrent cannot be
    /// told the folder of a torrent properly through its API.
    fn can_seed(&self) -> bool {
        false
    }
    /// Adds a torrent over its files, paused; starts it only when the check finds them
    /// complete, removes it otherwise (without them). Nothing is ever downloaded.
    async fn seed_existing(&self, _request: &SeedRequest) -> ClientResult<()> {
        Err(ClientError::Invalid(
            "this client cannot share existing files".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip_and_descriptions() {
        for kind in ClientKind::ALL {
            assert_eq!(ClientKind::parse(kind.as_str()), Some(kind));
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
        }
        assert_eq!(ClientKind::parse("rtorrent"), None);
        let list = clients();
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].default_url, "http://127.0.0.1:8080");
        assert_eq!(list[1].default_url, "http://127.0.0.1:9091");
        assert_eq!(list[2].default_url, "http://127.0.0.1:8112");
        assert_eq!(list[2].username, UsernameMode::None);
        assert!(!list[3].save_path);
        assert!(list[0].stops_after_metadata);
    }

    #[test]
    fn every_client_can_be_built() {
        for kind in ClientKind::ALL
            .into_iter()
            .filter(|kind| *kind != ClientKind::Builtin)
        {
            let client = connect(ClientConfig {
                kind,
                url: "http://127.0.0.1:1".into(),
                category: "gamedweller".into(),
                ..ClientConfig::default()
            })
            .unwrap();
            assert_eq!(
                client.capabilities().stop_after_metadata,
                kind.description().stops_after_metadata
            );
        }
        assert!(
            connect(ClientConfig {
                url: "127.0.0.1:8080".into(),
                ..ClientConfig::default()
            })
            .is_err()
        );
    }
}
