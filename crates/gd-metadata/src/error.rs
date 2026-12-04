use gd_core::CoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error("network error: {0}")]
    Network(String),

    #[error("the service answered with HTTP status {0}")]
    Status(u16),

    #[error("too many requests, try again in a moment")]
    RateLimited,

    #[error("unexpected response: {0}")]
    Parse(String),

    #[error("{0} not found")]
    NotFound(String),

    #[error("IGDB is not configured")]
    NotConfigured,

    #[error("authentication failed: {0}")]
    Auth(String),

    #[error(transparent)]
    Core(#[from] CoreError),
}

impl MetadataError {
    pub fn code(&self) -> &'static str {
        match self {
            MetadataError::Network(_) => "metadata.network",
            MetadataError::Status(_) => "metadata.status",
            MetadataError::RateLimited => "metadata.rate_limited",
            MetadataError::Parse(_) => "metadata.parse",
            MetadataError::NotFound(_) => "metadata.not_found",
            MetadataError::NotConfigured => "metadata.not_configured",
            MetadataError::Auth(_) => "metadata.auth",
            MetadataError::Core(error) => error.code(),
        }
    }
}

impl From<reqwest::Error> for MetadataError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            if status.as_u16() == 429 {
                return MetadataError::RateLimited;
            }
            return MetadataError::Status(status.as_u16());
        }
        if error.is_decode() {
            return MetadataError::Parse(error.to_string());
        }
        // Never include the URL: it may contain credentials.
        MetadataError::Network(error.without_url().to_string())
    }
}

impl From<serde_json::Error> for MetadataError {
    fn from(error: serde_json::Error) -> Self {
        MetadataError::Parse(error.to_string())
    }
}

pub type MetadataResult<T> = Result<T, MetadataError>;
