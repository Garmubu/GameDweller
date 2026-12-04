//! Shared HTTP client configuration.

use std::time::Duration;

use crate::error::{MetadataError, MetadataResult};

/// User agent sent to every metadata source.
pub const USER_AGENT: &str = concat!(
    "GameDweller/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/Garmubu/GameDweller)"
);

/// Builds an HTTP client with timeouts suitable for interactive use.
pub fn client() -> MetadataResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .gzip(true)
        .build()
        .map_err(|e| MetadataError::Network(e.to_string()))
}

/// Fails on non-success HTTP statuses (429 becomes [`MetadataError::RateLimited`]).
pub fn check_status(response: reqwest::Response) -> MetadataResult<reqwest::Response> {
    let status = response.status();
    if status.as_u16() == 429 {
        Err(MetadataError::RateLimited)
    } else if status.is_success() {
        Ok(response)
    } else {
        Err(MetadataError::Status(status.as_u16()))
    }
}
