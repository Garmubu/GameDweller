//! Prowlarr synchronisation: imports the indexers of a Prowlarr instance as Torznab
//! endpoints (`{prowlarr}/{id}/api`).

use std::time::Duration;

use serde::Deserialize;
use url::Url;

use crate::error::{IndexerError, IndexerResult};

const TIMEOUT: Duration = Duration::from_secs(15);

/// An indexer declared in Prowlarr.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProwlarrIndexer {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub priority: Option<i64>,
}

fn base_url(base: &str) -> IndexerResult<Url> {
    let url = Url::parse(base.trim().trim_end_matches('/'))
        .map_err(|e| IndexerError::Invalid(format!("invalid Prowlarr URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(IndexerError::Invalid(
            "the URL must use http or https".into(),
        ));
    }
    Ok(url)
}

fn endpoint(base: &str, path: &str) -> IndexerResult<String> {
    let url = base_url(base)?;
    Ok(format!("{}{path}", url.as_str().trim_end_matches('/')))
}

/// Torznab URL of a Prowlarr indexer.
pub fn torznab_url(base: &str, id: i64) -> IndexerResult<String> {
    endpoint(base, &format!("/{id}/api"))
}

async fn get_json<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    url: String,
    api_key: &str,
) -> IndexerResult<T> {
    let response = http
        .get(url)
        .header("X-Api-Key", api_key)
        .timeout(TIMEOUT)
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(IndexerError::Status(status.as_u16()));
    }
    response
        .json()
        .await
        .map_err(|e| IndexerError::Parse(e.without_url().to_string()))
}

/// Checks the connection. Returns the Prowlarr version.
pub async fn status(http: &reqwest::Client, base: &str, api_key: &str) -> IndexerResult<String> {
    #[derive(Deserialize)]
    struct Status {
        #[serde(default)]
        version: String,
    }
    let status: Status = get_json(http, endpoint(base, "/api/v1/system/status")?, api_key).await?;
    Ok(status.version)
}

/// Enabled torrent indexers of the instance.
pub async fn torrent_indexers(
    http: &reqwest::Client,
    base: &str,
    api_key: &str,
) -> IndexerResult<Vec<ProwlarrIndexer>> {
    let all: Vec<ProwlarrIndexer> =
        get_json(http, endpoint(base, "/api/v1/indexer")?, api_key).await?;
    Ok(keep_torrent_indexers(all))
}

pub fn keep_torrent_indexers(all: Vec<ProwlarrIndexer>) -> Vec<ProwlarrIndexer> {
    all.into_iter()
        .filter(|indexer| indexer.enable && indexer.protocol.eq_ignore_ascii_case("torrent"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls() {
        assert_eq!(
            torznab_url("http://localhost:9696/", 4).unwrap(),
            "http://localhost:9696/4/api"
        );
        assert_eq!(
            torznab_url("https://example.org/prowlarr", 12).unwrap(),
            "https://example.org/prowlarr/12/api"
        );
        assert!(torznab_url("localhost:9696", 1).is_err());
    }

    #[test]
    fn keeps_enabled_torrent_indexers() {
        let json = r#"[
            {"id": 1, "name": "Public", "enable": true, "protocol": "torrent", "priority": 25},
            {"id": 2, "name": "Usenet", "enable": true, "protocol": "usenet"},
            {"id": 3, "name": "Disabled", "enable": false, "protocol": "torrent"}
        ]"#;
        let all: Vec<ProwlarrIndexer> = serde_json::from_str(json).unwrap();
        let kept = keep_torrent_indexers(all);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name, "Public");
        assert_eq!(kept[0].priority, Some(25));
    }
}
