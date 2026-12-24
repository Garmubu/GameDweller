//! Indexers (sites of the Prowlarr definition catalog and Torznab feeds) and release name
//! analysis.
//!
//! No indexer is bundled with GameDweller: the user picks sites from the catalog downloaded
//! from the Prowlarr project, adds their own definitions, or enters Torznab feeds (Jackett,
//! Prowlarr...).

pub mod backoff;
pub mod cardigann;
pub mod catalog;
pub mod dlc;
pub mod download;
pub mod error;
pub mod links;
pub mod magnet;
pub mod release_name;
pub mod relevance;
pub mod search;
pub mod title;
pub mod torznab;

pub use error::{IndexerError, IndexerResult};
pub use release_name::{ParsedRelease, ReleaseType, parse_release_name};
pub use relevance::{LOW_RELEVANCE, release_relevance, year_of};
/// HTTP client crate used by the indexer functions (re-exported for the application).
pub use reqwest;

/// User agent of the requests to Torznab feeds, download links and the definition server.
pub const USER_AGENT: &str = concat!("GameDweller/", env!("CARGO_PKG_VERSION"));

/// Client builder with the GameDweller user agent and the given time limits.
pub(crate) fn client_builder(
    connect: std::time::Duration,
    total: std::time::Duration,
) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(connect)
        .timeout(total)
}

/// HTTP client for indexers and torrent clients: generous timeouts, no cookie sharing.
pub fn http_client() -> IndexerResult<reqwest::Client> {
    client_builder(
        std::time::Duration::from_secs(10),
        std::time::Duration::from_secs(60),
    )
    .gzip(true)
    .build()
    .map_err(|e| IndexerError::Network(e.to_string()))
}
