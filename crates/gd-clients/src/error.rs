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
