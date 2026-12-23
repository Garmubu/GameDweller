use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ClientError {
    #[error("cannot reach the torrent client: {0}")]
    Network(String),

    #[error("the torrent client rejected the user name or the password")]
    Auth,

    #[error("the torrent client refused the request (IP banned or CSRF protection)")]
    Forbidden,

    #[error("the torrent client answered with HTTP status {0}")]
    Status(u16),

    #[error("the torrent client refused to add the torrent")]
    AddFailed,

    #[error("unexpected answer from the torrent client: {0}")]
    Parse(String),

    #[error("invalid configuration: {0}")]
    Invalid(String),

    /// The address answers 404: wrong port or path.
    #[error("{0} not found: check the address of the web interface")]
    NotFound(String),

    /// The address redirects (usually the web page instead of the API).
    #[error("the address redirects to {0}: check the address and the port")]
    Redirect(String),

    /// Error reported by the client itself.
    #[error("the torrent client reported an error: {0}")]
    Rpc(String),

    #[error("version {0} of the torrent client is too old")]
    TooOld(String),

    /// Transmission refuses the computer address (`rpc-whitelist`).
    #[error("the torrent client refuses this computer (Transmission rpc-whitelist)")]
    Whitelist,

    /// The Deluge web interface is not connected to any daemon.
    #[error("the Deluge web interface is not connected to any daemon")]
    NoDaemon,

    /// The files are not all there: the cross-seed was removed, without them.
    #[error("the files do not match the torrent")]
    Incomplete,

    #[error("this torrent is already in the torrent client")]
    AlreadyThere,

    #[error("this torrent is no longer in the torrent client")]
    Missing,

    /// The integrated client failed, with its own code.
    #[error("{message}")]
    Builtin {
        code: &'static str,
        message: String,
        detail: Option<String>,
    },
}

impl ClientError {
    pub fn code(&self) -> &'static str {
        match self {
            ClientError::Network(_) => "client.network",
            ClientError::Auth => "client.auth",
            ClientError::Forbidden => "client.forbidden",
            ClientError::Status(_) => "client.status",
            ClientError::AddFailed => "client.add_failed",
            ClientError::Parse(_) => "client.parse",
            ClientError::Invalid(_) => "client.invalid",
            ClientError::NotFound(_) => "client.not_found",
            ClientError::Redirect(_) => "client.redirect",
            ClientError::Rpc(_) => "client.rpc",
            ClientError::TooOld(_) => "client.too_old",
            ClientError::Whitelist => "client.whitelist",
            ClientError::NoDaemon => "client.no_daemon",
            ClientError::Builtin { code, .. } => code,
            ClientError::Incomplete => "client.incomplete",
            ClientError::AlreadyThere => "client.already_there",
            ClientError::Missing => "client.missing",
        }
    }

    /// Variable part of the message (address, version, message of the client).
    pub fn detail(&self) -> Option<String> {
        match self {
            ClientError::Network(text)
            | ClientError::Parse(text)
            | ClientError::Invalid(text)
            | ClientError::NotFound(text)
            | ClientError::Redirect(text)
            | ClientError::Rpc(text)
            | ClientError::TooOld(text) => Some(text.clone()),
            ClientError::Status(status) => Some(status.to_string()),
            ClientError::Builtin { detail, .. } => detail.clone(),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for ClientError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            return ClientError::Status(status.as_u16());
        }
        if error.is_decode() {
            return ClientError::Parse(error.without_url().to_string());
        }
        ClientError::Network(error.without_url().to_string())
    }
}

pub type ClientResult<T> = Result<T, ClientError>;
