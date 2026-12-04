use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IndexerError {
    #[error("network error: {0}")]
    Network(String),

    #[error("no answer within the time limit")]
    Timeout,

    #[error("the indexer answered with HTTP status {0}")]
    Status(u16),

    #[error("the indexer reported an error: {0}")]
    Api(String),

    #[error("unexpected answer: {0}")]
    Parse(String),

    #[error("invalid configuration: {0}")]
    Invalid(String),
}

impl IndexerError {
    pub fn code(&self) -> &'static str {
        match self {
            IndexerError::Network(_) => "indexer.network",
            IndexerError::Timeout => "indexer.timeout",
            IndexerError::Status(401 | 403) => "indexer.unauthorized",
            IndexerError::Status(_) => "indexer.status",
            IndexerError::Api(_) => "indexer.api",
            IndexerError::Parse(_) => "indexer.parse",
            IndexerError::Invalid(_) => "indexer.invalid",
        }
    }
}

impl From<reqwest::Error> for IndexerError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            return IndexerError::Timeout;
        }
        if let Some(status) = error.status() {
            return IndexerError::Status(status.as_u16());
        }
        // The URL contains the API key: never include it in the message.
        IndexerError::Network(error.without_url().to_string())
    }
}

impl From<quick_xml::Error> for IndexerError {
    fn from(error: quick_xml::Error) -> Self {
        IndexerError::Parse(error.to_string())
    }
}

pub type IndexerResult<T> = Result<T, IndexerError>;
