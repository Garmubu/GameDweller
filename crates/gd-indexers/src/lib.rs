//! Torznab indexers, Prowlarr synchronisation and release name analysis.
//!
//! No indexer is bundled with GameDweller: the user configures their own Torznab endpoints
//! (Jackett, Prowlarr, or any compatible service).

pub mod download;
pub mod error;
pub mod links;
pub mod prowlarr;
pub mod release_name;
pub mod relevance;
pub mod search;
pub mod torznab;

pub use error::{IndexerError, IndexerResult};
pub use release_name::{ParsedRelease, ReleaseType, parse_release_name};
pub use relevance::{LOW_RELEVANCE, relevance};
/// HTTP client crate used by the indexer functions (re-exported for the application).
pub use reqwest;

/// HTTP client for indexers and torrent clients: generous timeouts, no cookie sharing.
pub fn http_client() -> IndexerResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("GameDweller/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .gzip(true)
        .build()
        .map_err(|e| IndexerError::Network(e.to_string()))
}
