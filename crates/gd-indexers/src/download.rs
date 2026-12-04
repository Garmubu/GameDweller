//! Retrieval of the `.torrent` file of a release.
//!
//! Indexer download links either return the `.torrent` file or redirect to a magnet link.
//! Redirects are followed by hand so that a redirection to `magnet:` can be captured.

use std::time::Duration;

use reqwest::header::LOCATION;
use url::Url;

use crate::error::{IndexerError, IndexerResult};

/// Maximum size of a `.torrent` file.
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(30);

/// What a download link points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentPayload {
    File { name: String, bytes: Vec<u8> },
    Magnet(String),
}

/// HTTP client that does not follow redirects (see [`fetch_torrent`]).
pub fn no_redirect_client() -> IndexerResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("GameDweller/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(TIMEOUT)
        .build()
        .map_err(|e| IndexerError::Network(e.to_string()))
}

/// File name announced by a `Content-Disposition` header.
fn attachment_name(header: &str) -> Option<String> {
    let start = header.find("filename=")? + "filename=".len();
    let name = header[start..].split(';').next()?.trim().trim_matches('"');
    (!name.is_empty()).then(|| name.to_owned())
}

/// Downloads the content behind an indexer link.
pub async fn fetch_torrent(client: &reqwest::Client, link: &str) -> IndexerResult<TorrentPayload> {
    if link.starts_with("magnet:") {
        return Ok(TorrentPayload::Magnet(link.to_owned()));
    }
    let mut url = Url::parse(link)
        .map_err(|e| IndexerError::Invalid(format!("invalid download link: {e}")))?;
    for _ in 0..=MAX_REDIRECTS {
        let response = client.get(url.clone()).send().await?;
        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| IndexerError::Parse("redirect without location".into()))?;
            if location.starts_with("magnet:") {
                return Ok(TorrentPayload::Magnet(location.to_owned()));
            }
            url = url
                .join(location)
                .map_err(|e| IndexerError::Parse(format!("invalid redirect: {e}")))?;
            continue;
        }
        if !status.is_success() {
            return Err(IndexerError::Status(status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_BYTES as u64)
        {
            return Err(IndexerError::Parse("the torrent file is too large".into()));
        }
        let name = response
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .and_then(attachment_name)
            .unwrap_or_else(|| "release.torrent".to_owned());
        let bytes = response.bytes().await?;
        if bytes.len() > MAX_BYTES {
            return Err(IndexerError::Parse("the torrent file is too large".into()));
        }
        return Ok(TorrentPayload::File {
            name,
            bytes: bytes.to_vec(),
        });
    }
    Err(IndexerError::Parse("too many redirects".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_disposition_names() {
        assert_eq!(
            attachment_name("attachment; filename=\"Game.torrent\"").as_deref(),
            Some("Game.torrent")
        );
        assert_eq!(
            attachment_name("attachment; filename=a.torrent; size=3").as_deref(),
            Some("a.torrent")
        );
        assert_eq!(attachment_name("inline"), None);
    }

    #[tokio::test]
    async fn magnets_are_returned_as_is() {
        let client = no_redirect_client().unwrap();
        let payload = fetch_torrent(&client, "magnet:?xt=urn:btih:abc")
            .await
            .unwrap();
        assert_eq!(
            payload,
            TorrentPayload::Magnet("magnet:?xt=urn:btih:abc".into())
        );
        assert!(matches!(
            fetch_torrent(&client, "not a url").await,
            Err(IndexerError::Invalid(_))
        ));
    }
}
