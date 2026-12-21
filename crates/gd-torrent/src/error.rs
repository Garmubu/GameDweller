//! Errors of the integrated client.

use gd_clients::ClientError;

/// An error of the integrated client, with a stable code for its translation.
#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    #[error("this is not a usable .torrent file: {0}")]
    InvalidTorrent(String),
    #[error("this is not a magnet link GameDweller can use")]
    InvalidMagnet,
    #[error(
        "this magnet link names no HTTP tracker: it cannot be used through a proxy, which \
         turns off the other ways to find peers"
    )]
    NoHttpTracker,
    #[error("no peer sent the file list of the magnet link in time")]
    MetadataTimeout,
    #[error("choose the download folder of the integrated client")]
    NoFolder,
    #[error("GameDweller cannot write in the download folder {0}")]
    Folder(String),
    #[error("the proxy address must be written as host:port")]
    Proxy,
    #[error("the proxy {0} cannot be reached")]
    ProxyUnreachable(String),
    #[error("port {0} is already used by another program")]
    PortBusy(u16),
    #[error("the integrated client could not start: {0}")]
    Start(String),
    #[error("the integrated client failed: {0}")]
    Engine(String),
}

impl TorrentError {
    pub fn code(&self) -> &'static str {
        match self {
            TorrentError::InvalidTorrent(_) => "torrent.invalid",
            TorrentError::InvalidMagnet => "torrent.magnet",
            TorrentError::NoHttpTracker => "torrent.no_http_tracker",
            TorrentError::MetadataTimeout => "torrent.metadata_timeout",
            TorrentError::NoFolder => "torrent.no_folder",
            TorrentError::Folder(_) => "torrent.folder",
            TorrentError::Proxy => "torrent.proxy",
            TorrentError::ProxyUnreachable(_) => "torrent.proxy_unreachable",
            TorrentError::PortBusy(_) => "torrent.port_busy",
            TorrentError::Start(_) => "torrent.start",
            TorrentError::Engine(_) => "torrent.engine",
        }
    }

    /// The variable part of the message.
    pub fn detail(&self) -> Option<String> {
        match self {
            TorrentError::InvalidTorrent(detail)
            | TorrentError::Start(detail)
            | TorrentError::Folder(detail)
            | TorrentError::ProxyUnreachable(detail)
            | TorrentError::Engine(detail) => Some(detail.clone()),
            TorrentError::PortBusy(port) => Some(port.to_string()),
            _ => None,
        }
    }

    pub(crate) fn engine(error: anyhow::Error) -> Self {
        TorrentError::Engine(format!("{error:#}"))
    }
}

impl From<TorrentError> for ClientError {
    fn from(error: TorrentError) -> Self {
        ClientError::Builtin {
            code: error.code(),
            message: error.to_string(),
            detail: error.detail(),
        }
    }
}

impl From<gd_core::error::CoreError> for TorrentError {
    fn from(error: gd_core::error::CoreError) -> Self {
        TorrentError::Engine(error.to_string())
    }
}

pub type TorrentResult<T> = Result<T, TorrentError>;
