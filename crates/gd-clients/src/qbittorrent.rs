//! qBittorrent connector (Web API v2).
//!
//! qBittorrent 5 renamed the `paused` parameter to `stopped` and the `resume`/`pause`
//! endpoints to `start`/`stop` (Web API 2.11). The connector reads the Web API version and
//! adapts its requests.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use tokio::sync::Mutex;
use url::Url;

use crate::error::{ClientError, ClientResult};
use crate::http;
use crate::seed::{self, SEED_CATEGORY, SeedRequest, SeedSteps};
use crate::tracker::{known, known_ratio};
use crate::{
    AddOptions, ClientInfo, TorrentClient, TorrentFile, TorrentSource, TorrentStatus, Tracker,
    TrackerState, TransferState,
};

/// First Web API version of qBittorrent 5 (`stopped`, `start`, `stop`).
const API_V5: (u32, u32, u32) = (2, 11, 0);
/// qBittorrent reports an infinite ETA as 100 days.
const INFINITE_ETA: i64 = 8_640_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QBittorrentConfig {
    /// Web UI address, e.g. `http://localhost:8080`.
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    /// Download folder; the category folder of qBittorrent is used otherwise.
    pub save_path: Option<String>,
}

#[derive(Debug, Default)]
struct Session {
    logged_in: bool,
    api_version: Option<(u32, u32, u32)>,
}

pub struct QBittorrent {
    http: reqwest::Client,
    base: Url,
    config: QBittorrentConfig,
    session: Mutex<Session>,
}

/// Parses `2.11.2` (or `v2.11`) into a comparable tuple.
pub fn parse_api_version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    Some((major, minor, patch))
}

/// Maps a qBittorrent state string to a [`TransferState`].
pub fn map_state(state: &str, progress: f64) -> TransferState {
    match state {
        "error" | "missingFiles" => TransferState::Error,
        "metaDL" | "forcedMetaDL" => TransferState::Metadata,
        "uploading" | "stalledUP" | "pausedUP" | "stoppedUP" | "queuedUP" | "forcedUP"
        | "checkingUP" => TransferState::Completed,
        "downloading" | "forcedDL" => TransferState::Downloading,
        "stalledDL" => TransferState::Stalled,
        "pausedDL" | "stoppedDL" => {
            if progress >= 1.0 {
                TransferState::Completed
            } else {
                TransferState::Paused
            }
        }
        "queuedDL" => TransferState::Queued,
        "checkingDL" | "checkingResumeData" | "moving" | "allocating" => TransferState::Checking,
        _ => TransferState::Unknown,
    }
}

/// qBittorrent 4 says "paused", qBittorrent 5 "stopped".
fn is_stopped(state: &str) -> bool {
    state.starts_with("paused") || state.starts_with("stopped")
}

#[derive(Debug, Deserialize)]
struct RawFile {
    #[serde(default)]
    index: Option<usize>,
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    priority: i64,
}

#[derive(Debug, Deserialize)]
struct RawTorrent {
    hash: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    dlspeed: i64,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    save_path: String,
    #[serde(default)]
    content_path: Option<String>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    ratio: Option<f64>,
    #[serde(default)]
    upspeed: Option<i64>,
    #[serde(default)]
    num_seeds: Option<i64>,
    #[serde(default)]
    num_leechs: Option<i64>,
    #[serde(default)]
    num_complete: Option<i64>,
    #[serde(default)]
    num_incomplete: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RawTracker {
    url: String,
    #[serde(default)]
    status: i64,
    #[serde(default)]
    num_seeds: Option<i64>,
    #[serde(default)]
    num_leeches: Option<i64>,
    #[serde(default)]
    msg: String,
}

pub fn parse_files(json: &str) -> ClientResult<Vec<TorrentFile>> {
    let raw: Vec<RawFile> =
        serde_json::from_str(json).map_err(|e| ClientError::Parse(e.to_string()))?;
    Ok(raw
        .into_iter()
        .enumerate()
        .map(|(position, file)| TorrentFile {
            index: file.index.unwrap_or(position),
            name: file.name.replace('\\', "/"),
            size: file.size,
            progress: file.progress,
            priority: file.priority,
        })
        .collect())
}

pub fn parse_torrents(json: &str) -> ClientResult<Vec<TorrentStatus>> {
    let raw: Vec<RawTorrent> =
        serde_json::from_str(json).map_err(|e| ClientError::Parse(e.to_string()))?;
    Ok(raw
        .into_iter()
        .map(|torrent| (is_stopped(&torrent.state), torrent))
        .map(|(stopped, torrent)| TorrentStatus {
            state: map_state(&torrent.state, torrent.progress),
            hash: torrent.hash.to_ascii_lowercase(),
            name: torrent.name,
            raw_state: torrent.state,
            progress: torrent.progress.clamp(0.0, 1.0),
            download_speed: torrent.dlspeed.max(0),
            eta_seconds: (0..INFINITE_ETA)
                .contains(&torrent.eta)
                .then_some(torrent.eta),
            size: torrent.size,
            save_path: torrent.save_path,
            content_path: torrent.content_path.filter(|path| !path.is_empty()),
            category: torrent.category,
            ratio: known_ratio(torrent.ratio),
            upload_speed: known(torrent.upspeed),
            seeds: known(torrent.num_seeds),
            peers: known(torrent.num_leechs),
            swarm_seeds: known(torrent.num_complete),
            swarm_peers: known(torrent.num_incomplete),
            stopped,
        })
        .collect())
}

fn parse_trackers(json: &str) -> ClientResult<Vec<Tracker>> {
    let raw: Vec<RawTracker> =
        serde_json::from_str(json).map_err(|e| ClientError::Parse(e.to_string()))?;
    Ok(raw
        .into_iter()
        // the other sources of peers: "** [DHT] **", "** [PeX] **", "** [LSD] **"
        .filter(|tracker| !tracker.url.starts_with("**"))
        .map(|raw| {
            let mut tracker = Tracker::new(&raw.url);
            match raw.status {
                1 => tracker.state = Some(TrackerState::Waiting),
                // 3: being updated
                2 | 3 => tracker.state = Some(TrackerState::Working),
                4.. => tracker.failed(&raw.msg),
                _ => {}
            }
            tracker.seeds = known(raw.num_seeds);
            tracker.peers = known(raw.num_leeches);
            tracker
        })
        .collect())
}

impl QBittorrent {
    pub fn new(config: QBittorrentConfig) -> ClientResult<Self> {
        let mut base = http::parse_base(&config.url)?;
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ClientError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base,
            config,
            session: Mutex::new(Session::default()),
        })
    }

    fn endpoint(&self, path: &str) -> ClientResult<Url> {
        self.base
            .join(&format!("api/v2/{path}"))
            .map_err(|e| ClientError::Invalid(e.to_string()))
    }

    /// qBittorrent checks the `Referer`/`Origin` headers against its own address.
    fn origin(&self) -> String {
        self.base.as_str().trim_end_matches('/').to_owned()
    }

    async fn login(&self) -> ClientResult<()> {
        let username = self.config.username.clone().unwrap_or_default();
        let password = self.config.password.clone().unwrap_or_default();
        let response = self
            .http
            .post(self.endpoint("auth/login")?)
            .header("Referer", self.origin())
            .form(&[("username", username), ("password", password)])
            .send()
            .await?;
        match response.status().as_u16() {
            // qBittorrent 5.2 answers 204 (no content) where older versions said "Ok.".
            200..=299 => {
                let text = response.text().await?;
                if text.trim().eq_ignore_ascii_case("Fails.") {
                    Err(ClientError::Auth)
                } else {
                    Ok(())
                }
            }
            401 => Err(ClientError::Auth),
            403 => Err(ClientError::Forbidden),
            status => Err(ClientError::Status(status)),
        }
    }

    async fn ensure_session(&self, force: bool) -> ClientResult<(u32, u32, u32)> {
        let mut session = self.session.lock().await;
        if force {
            session.logged_in = false;
        }
        if !session.logged_in {
            if self
                .config
                .username
                .as_deref()
                .is_some_and(|u| !u.is_empty())
            {
                self.login().await?;
            }
            session.logged_in = true;
            session.api_version = None;
        }
        if let Some(version) = session.api_version {
            return Ok(version);
        }
        let response = self
            .http
            .get(self.endpoint("app/webapiVersion")?)
            .header("Referer", self.origin())
            .send()
            .await?;
        match response.status().as_u16() {
            200..=299 => {}
            401 | 403 => {
                session.logged_in = false;
                return Err(if self.config.username.is_some() {
                    ClientError::Forbidden
                } else {
                    ClientError::Auth
                });
            }
            status => return Err(ClientError::Status(status)),
        }
        let text = response.text().await?;
        let version = parse_api_version(&text)
            .ok_or_else(|| ClientError::Parse(format!("unknown Web API version '{text}'")))?;
        session.api_version = Some(version);
        Ok(version)
    }

    /// Sends a request built by `build`, logging in again once if the session expired.
    async fn send<F>(&self, build: F) -> ClientResult<reqwest::Response>
    where
        F: Fn(&Self, (u32, u32, u32)) -> ClientResult<reqwest::RequestBuilder>,
    {
        for attempt in 0..2 {
            let version = self.ensure_session(attempt > 0).await?;
            let response = build(self, version)?
                .header("Referer", self.origin())
                .send()
                .await?;
            match response.status().as_u16() {
                403 if attempt == 0 => continue,
                403 => return Err(ClientError::Forbidden),
                status if !(200..300).contains(&status) => {
                    return Err(ClientError::Status(status));
                }
                _ => return Ok(response),
            }
        }
        Err(ClientError::Forbidden)
    }

    /// Reads something of a torrent.
    async fn get_of(&self, path: &str, hash: &str) -> ClientResult<String> {
        let url = self.endpoint(path)?;
        Ok(self
            .send(|this, _| Ok(this.http.get(url.clone()).query(&[("hash", hash)])))
            .await
            .map_err(|error| match error {
                ClientError::Status(404) => ClientError::Missing,
                error => error,
            })?
            .text()
            .await?)
    }

    async fn post_form(&self, path: &str, form: Vec<(&'static str, String)>) -> ClientResult<()> {
        let url = self.endpoint(path)?;
        self.send(|this, _| Ok(this.http.post(url.clone()).form(&form)))
            .await?;
        Ok(())
    }

    fn is_v5(version: (u32, u32, u32)) -> bool {
        version >= API_V5
    }
}

#[async_trait]
impl TorrentClient for QBittorrent {
    async fn test(&self) -> ClientResult<ClientInfo> {
        let api = self.ensure_session(true).await?;
        let url = self.endpoint("app/version")?;
        let version = self
            .send(|this, _| Ok(this.http.get(url.clone())))
            .await?
            .text()
            .await?;
        Ok(ClientInfo {
            name: "qBittorrent".into(),
            version: version.trim().to_owned(),
            api_version: format!("{}.{}.{}", api.0, api.1, api.2),
            warnings: Vec::new(),
        })
    }

    async fn ensure_category(&self, category: &str) -> ClientResult<()> {
        let url = self.endpoint("torrents/createCategory")?;
        let category = category.to_owned();
        let result = self
            .send(|this, _| {
                Ok(this
                    .http
                    .post(url.clone())
                    .form(&[("category", category.as_str()), ("savePath", "")]))
            })
            .await;
        match result {
            // 409: the category already exists.
            Ok(_) | Err(ClientError::Status(409)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()> {
        let url = self.endpoint("torrents/add")?;
        let response = self
            .send(|this, version| {
                let mut form = Form::new()
                    .text("category", options.category.clone())
                    .text("tags", options.tags.join(","));
                if let Some(path) = this
                    .config
                    .save_path
                    .as_deref()
                    .filter(|path| !path.trim().is_empty())
                {
                    form = form
                        .text("savepath", path.trim().to_owned())
                        .text("autoTMM", "false");
                }
                let stopped_param = if Self::is_v5(version) {
                    "stopped"
                } else {
                    "paused"
                };
                if options.stop_after_metadata {
                    form = form.text("stopCondition", "MetadataReceived");
                } else if options.stopped {
                    form = form.text(stopped_param, "true");
                }
                form = match &source {
                    TorrentSource::Magnet(link) => form.text("urls", link.clone()),
                    TorrentSource::File { name, bytes } => {
                        let part = Part::bytes(bytes.clone())
                            .file_name(name.clone())
                            .mime_str("application/x-bittorrent")
                            .map_err(|e| ClientError::Invalid(e.to_string()))?;
                        form.part("torrents", part)
                    }
                };
                Ok(this.http.post(url.clone()).multipart(form))
            })
            .await?;
        let text = response.text().await?;
        if text.trim().eq_ignore_ascii_case("Fails.") {
            return Err(ClientError::AddFailed);
        }
        Ok(())
    }

    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>> {
        parse_files(&self.get_of("torrents/files", hash).await?)
    }

    async fn trackers(&self, hash: &str) -> ClientResult<Vec<Tracker>> {
        parse_trackers(&self.get_of("torrents/trackers", hash).await?)
    }

    async fn set_file_priority(
        &self,
        hash: &str,
        indexes: &[usize],
        priority: u8,
    ) -> ClientResult<()> {
        if indexes.is_empty() {
            return Ok(());
        }
        let ids = indexes
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join("|");
        self.post_form(
            "torrents/filePrio",
            vec![
                ("hash", hash.to_owned()),
                ("id", ids),
                ("priority", priority.to_string()),
            ],
        )
        .await
    }

    async fn start(&self, hash: &str) -> ClientResult<()> {
        let version = self.ensure_session(false).await?;
        let path = if Self::is_v5(version) {
            "torrents/start"
        } else {
            "torrents/resume"
        };
        self.post_form(path, vec![("hashes", hash.to_owned())])
            .await
    }

    async fn stop(&self, hash: &str) -> ClientResult<()> {
        let version = self.ensure_session(false).await?;
        let path = if Self::is_v5(version) {
            "torrents/stop"
        } else {
            "torrents/pause"
        };
        self.post_form(path, vec![("hashes", hash.to_owned())])
            .await
    }

    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let url = self.endpoint("torrents/info")?;
        let joined = hashes.join("|");
        let text = self
            .send(|this, _| {
                Ok(this
                    .http
                    .get(url.clone())
                    .query(&[("hashes", joined.as_str())]))
            })
            .await?
            .text()
            .await?;
        parse_torrents(&text)
    }

    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()> {
        self.post_form(
            "torrents/delete",
            vec![
                ("hashes", hash.to_owned()),
                ("deleteFiles", delete_files.to_string()),
            ],
        )
        .await
    }

    fn can_seed(&self) -> bool {
        true
    }

    async fn seed_existing(&self, request: &SeedRequest) -> ClientResult<()> {
        seed::run(self, request).await
    }
}

#[async_trait]
impl SeedSteps for QBittorrent {
    async fn add_paused(&self, request: &SeedRequest) -> ClientResult<()> {
        self.ensure_category(SEED_CATEGORY).await?;
        let url = self.endpoint("torrents/add")?;
        let response = self
            .send(|this, version| {
                let stopped = if Self::is_v5(version) {
                    "stopped"
                } else {
                    "paused"
                };
                let part = Part::bytes(request.file.clone())
                    .file_name(request.file_name.clone())
                    .mime_str("application/x-bittorrent")
                    .map_err(|e| ClientError::Invalid(e.to_string()))?;
                // the files stay exactly where they are: no managed folder, no sub-folder,
                // no folder for incomplete downloads
                let form = Form::new()
                    .text("category", SEED_CATEGORY)
                    .text("tags", request.tag.clone())
                    .text("savepath", request.save_path.clone())
                    .text("autoTMM", "false")
                    .text("contentLayout", "Original")
                    .text("useDownloadPath", "false")
                    .text(stopped, "true")
                    .part("torrents", part);
                Ok(this.http.post(url.clone()).multipart(form))
            })
            .await?;
        if response.text().await?.trim().eq_ignore_ascii_case("Fails.") {
            return Err(ClientError::AddFailed);
        }
        Ok(())
    }

    async fn recheck(&self, hash: &str) -> ClientResult<()> {
        self.post_form("torrents/recheck", vec![("hashes", hash.to_owned())])
            .await
    }

    fn is_checking(&self, raw_state: &str) -> bool {
        raw_state.starts_with("checking") || raw_state == "moving"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_versions() {
        assert_eq!(parse_api_version("2.11.2"), Some((2, 11, 2)));
        assert_eq!(parse_api_version("v2.8"), Some((2, 8, 0)));
        assert_eq!(parse_api_version("garbage"), None);
        assert!(QBittorrent::is_v5((2, 11, 0)));
        assert!(QBittorrent::is_v5((2, 12, 1)));
        assert!(!QBittorrent::is_v5((2, 9, 3)));
    }

    #[test]
    fn states() {
        assert_eq!(map_state("downloading", 0.2), TransferState::Downloading);
        assert_eq!(map_state("stalledDL", 0.2), TransferState::Stalled);
        assert_eq!(map_state("metaDL", 0.0), TransferState::Metadata);
        assert_eq!(map_state("pausedDL", 0.5), TransferState::Paused);
        assert_eq!(map_state("stoppedDL", 1.0), TransferState::Completed);
        assert_eq!(map_state("stalledUP", 1.0), TransferState::Completed);
        assert_eq!(map_state("missingFiles", 0.4), TransferState::Error);
        assert_eq!(
            map_state("checkingResumeData", 0.4),
            TransferState::Checking
        );
        assert_eq!(map_state("whatever", 0.4), TransferState::Unknown);
    }

    #[test]
    fn files_are_parsed() {
        let json = r#"[
            {"index": 0, "name": "Game/setup.exe", "size": 1000, "progress": 0.5, "priority": 1},
            {"name": "Game\\readme.txt.lnk", "size": 10, "progress": 0, "priority": 1}
        ]"#;
        let files = parse_files(json).unwrap();
        assert_eq!(files[0].index, 0);
        assert_eq!(files[1].index, 1);
        assert_eq!(files[1].name, "Game/readme.txt.lnk");
    }

    #[test]
    fn torrents_are_parsed() {
        let json = r#"[{
            "hash": "ABCDEF", "name": "Game", "state": "downloading", "progress": 0.25,
            "dlspeed": 1048576, "eta": 8640000, "size": 4096, "save_path": "D:\\Downloads\\",
            "content_path": "D:\\Downloads\\Game", "category": "gamedweller"
        }]"#;
        let torrents = parse_torrents(json).unwrap();
        assert_eq!(torrents[0].hash, "abcdef");
        assert_eq!(torrents[0].state, TransferState::Downloading);
        assert_eq!(torrents[0].eta_seconds, None);
        assert_eq!(torrents[0].download_speed, 1_048_576);
        assert_eq!(
            torrents[0].content_path.as_deref(),
            Some("D:\\Downloads\\Game")
        );
    }

    #[test]
    fn configuration_is_validated() {
        assert!(
            QBittorrent::new(QBittorrentConfig {
                url: "localhost:8080".into(),
                username: None,
                password: None,
                save_path: None,
            })
            .is_err()
        );
        let client = QBittorrent::new(QBittorrentConfig {
            url: "http://localhost:8080/qbt".into(),
            username: None,
            password: None,
            save_path: None,
        })
        .unwrap();
        assert_eq!(
            client.endpoint("app/version").unwrap().as_str(),
            "http://localhost:8080/qbt/api/v2/app/version"
        );
    }

    #[tokio::test]
    async fn unreachable_client_reports_a_network_error() {
        let client = QBittorrent::new(QBittorrentConfig {
            url: "http://127.0.0.1:9".into(),
            username: None,
            password: None,
            save_path: None,
        })
        .unwrap();
        assert!(matches!(client.test().await, Err(ClientError::Network(_))));
    }

    #[tokio::test]
    async fn qbittorrent_5_2_answers_204_without_content() {
        use crate::test_server::{Response, Server};
        let server = Server::start(
            |request| match request.path.split('?').next().unwrap_or("") {
                "/api/v2/auth/login" => {
                    if request.text().contains("password=secret") {
                        Response::status(204).with_header("Set-Cookie", "SID=s52; path=/")
                    } else {
                        Response::status(401)
                    }
                }
                _ if request.header("cookie") != Some("SID=s52") => Response::status(403),
                "/api/v2/app/webapiVersion" => Response::text(200, "2.12.0"),
                "/api/v2/app/version" => Response::text(200, "v5.2.0"),
                "/api/v2/torrents/info" => Response::text(200, "[]"),
                // every action without data: category, add, start, stop, priorities
                _ => Response::status(204),
            },
        )
        .await;
        let client = QBittorrent::new(QBittorrentConfig {
            url: server.url.clone(),
            username: Some("admin".into()),
            password: Some("secret".into()),
            save_path: None,
        })
        .unwrap();
        let info = client.test().await.unwrap();
        assert_eq!(info.version, "v5.2.0");
        client.ensure_category("gamedweller").await.unwrap();
        let options = AddOptions {
            category: "gamedweller".into(),
            tags: vec!["gamedweller".into()],
            stopped: true,
            stop_after_metadata: false,
            info_hash: None,
        };
        client
            .add(
                TorrentSource::Magnet("magnet:?xt=urn:btih:abc".into()),
                &options,
            )
            .await
            .unwrap();
        client.set_file_priority("abc", &[0], 0).await.unwrap();
        client.start("abc").await.unwrap();
        client.stop("abc").await.unwrap();
        assert!(client.statuses(&["abc".into()]).await.unwrap().is_empty());
        client.remove("abc", false).await.unwrap();

        let refused = QBittorrent::new(QBittorrentConfig {
            url: server.url.clone(),
            username: Some("admin".into()),
            password: Some("wrong".into()),
            save_path: None,
        })
        .unwrap();
        assert_eq!(refused.test().await.map(|_| ()), Err(ClientError::Auth));
    }

    #[tokio::test]
    async fn login_add_stopped_and_start_with_qbittorrent_5() {
        use crate::test_server::{Response, Server};
        let server = Server::start(
            |request| match request.path.split('?').next().unwrap_or("") {
                "/api/v2/auth/login" => {
                    if request.text().contains("password=secret") {
                        Response::text(200, "Ok.").with_header("Set-Cookie", "SID=s1; path=/")
                    } else {
                        Response::text(200, "Fails.")
                    }
                }
                _ if request.header("cookie") != Some("SID=s1") => Response::status(403),
                "/api/v2/app/webapiVersion" => Response::text(200, "2.11.2"),
                "/api/v2/app/version" => Response::text(200, "v5.0.2"),
                "/api/v2/torrents/files" => Response::text(
                    200,
                    r#"[{"index":0,"name":"Game/setup.exe","size":10,"progress":0,"priority":1}]"#,
                ),
                _ => Response::text(200, "Ok."),
            },
        )
        .await;
        let client = QBittorrent::new(QBittorrentConfig {
            url: server.url.clone(),
            username: Some("admin".into()),
            password: Some("secret".into()),
            save_path: Some("D:\\Jeux\\Torrents".into()),
        })
        .unwrap();
        let info = client.test().await.unwrap();
        assert_eq!(info.version, "v5.0.2");
        assert_eq!(info.api_version, "2.11.2");
        let options = AddOptions {
            category: "gamedweller".into(),
            tags: vec!["gamedweller".into()],
            stopped: true,
            stop_after_metadata: false,
            info_hash: None,
        };
        client
            .add(
                TorrentSource::File {
                    name: "game.torrent".into(),
                    bytes: b"d4:infoe".to_vec(),
                },
                &options,
            )
            .await
            .unwrap();
        assert_eq!(client.files("abc").await.unwrap().len(), 1);
        client.start("abc").await.unwrap();
        let requests = server.requests();
        let add = requests
            .iter()
            .find(|r| r.path == "/api/v2/torrents/add")
            .unwrap()
            .text();
        assert!(add.contains("name=\"stopped\"\r\n\r\ntrue"), "{add}");
        assert!(
            add.contains("name=\"savepath\"\r\n\r\nD:\\Jeux\\Torrents"),
            "{add}"
        );
        assert!(requests.iter().any(|r| r.path == "/api/v2/torrents/start"));

        let refused = QBittorrent::new(QBittorrentConfig {
            url: server.url.clone(),
            username: Some("admin".into()),
            password: Some("wrong".into()),
            save_path: None,
        })
        .unwrap();
        assert_eq!(refused.test().await.map(|_| ()), Err(ClientError::Auth));
    }
}
