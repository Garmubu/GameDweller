//! Errors of the integrated client.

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
            TorrentError::Start(_) => "torrent.start",
            TorrentError::Engine(_) => "torrent.engine",
        }
    }

    /// The variable part of the message.
    pub fn detail(&self) -> Option<String> {
        match self {
            TorrentError::InvalidTorrent(detail)
            | TorrentError::Start(detail)
            | TorrentError::Engine(detail) => Some(detail.clone()),
            _ => None,
        }
    }

    pub(crate) fn engine(error: anyhow::Error) -> Self {
        TorrentError::Engine(format!("{error:#}"))
    }
}

pub type TorrentResult<T> = Result<T, TorrentError>;
