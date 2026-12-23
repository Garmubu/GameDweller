//! Transmission connector (RPC), ported from cinearr (itself a port of Radarr's
//! `TransmissionProxy`).
//!
//! - Session: the first request answers 409 with `X-Transmission-Session-Id`, which is sent
//!   again with every request.
//! - Added stopped: `torrent-add` with `paused`. Transmission cannot stop a magnet once its
//!   metadata is known: the transfer starts and GameDweller stops it as soon as the file list
//!   is known.
//! - Category: a label with Transmission 4, a sub-folder of the download folder before.
//! - File priority: `files-unwanted` / `files-wanted` of `torrent-set`.

use std::sync::Mutex;

use async_trait::async_trait;
use gd_common::sync::lock;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::error::{ClientError, ClientResult};
use crate::http::{self, base64, join_remote};
use crate::seed::{self, SEED_CATEGORY, SeedRequest, SeedSteps};
use crate::tracker::{known, known_ratio};
use crate::{
    AddOptions, Capabilities, ClientConfig, ClientInfo, TorrentClient, TorrentFile, TorrentSource,
    TorrentStatus, Tracker, TrackerState, TransferState,
};

const SESSION_HEADER: &str = "X-Transmission-Session-Id";
/// Oldest supported version (Radarr's minimum).
const MIN_VERSION: (u32, u32) = (2, 40);

#[derive(Debug, Default)]
struct State {
    session: Option<String>,
    prepared: bool,
    /// Transmission 4: labels instead of a sub-folder.
    labels: bool,
    /// Folder given to `torrent-add` (`None`: the client default).
    download_dir: Option<String>,
}

pub struct Transmission {
    http: reqwest::Client,
    rpc: Url,
    config: ClientConfig,
    state: Mutex<State>,
}

/// Address of the RPC: `/transmission/rpc` unless the address gives another path.
pub fn rpc_url(address: &str) -> ClientResult<Url> {
    let base = http::parse_base(address)?;
    let path = http::trimmed_path(&base, &["/rpc", "/web"]);
    let path = if path.is_empty() {
        "/transmission/rpc".to_owned()
    } else {
        format!("{path}/rpc")
    };
    Ok(http::with_path(&base, &path))
}

/// `4.0.5 (a6fe2a64aa)` → `(4, 0)`.
fn major_minor(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.trim().split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

impl Transmission {
    pub fn new(config: ClientConfig) -> ClientResult<Self> {
        Ok(Self {
            http: http::client()?,
            rpc: rpc_url(&config.url)?,
            config,
            state: Mutex::new(State::default()),
        })
    }

    /// Sends an RPC request and returns its `arguments`.
    async fn call(&self, method: &str, arguments: Value) -> ClientResult<Value> {
        let body = json!({ "method": method, "arguments": arguments });
        for _ in 0..3 {
            let mut request = self
                .http
                .post(self.rpc.clone())
                .header("Accept", "application/json")
                .json(&body);
            let username = self.config.username.as_deref().unwrap_or_default();
            let password = self.config.password.as_deref().unwrap_or_default();
            if !username.is_empty() || !password.is_empty() {
                request = request.basic_auth(username, Some(password));
            }
            if let Some(session) = lock(&self.state).session.clone() {
                request = request.header(SESSION_HEADER, session);
            }
            let response = request.send().await?;
            if response.status().as_u16() == 409 {
                let session = response
                    .headers()
                    .get(SESSION_HEADER)
                    .and_then(|value| value.to_str().ok())
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| ClientError::Parse("no session id".into()))?
                    .to_owned();
                lock(&self.state).session = Some(session);
                continue;
            }
            let response = match http::check(response) {
                Err(ClientError::Forbidden) => return Err(ClientError::Whitelist),
                other => other?,
            };
            let answer: Value = response
                .json()
                .await
                .map_err(|e| ClientError::Parse(e.without_url().to_string()))?;
            let result = answer.get("result").and_then(Value::as_str).unwrap_or("");
            if result != "success" {
                return Err(ClientError::Rpc(result.to_owned()));
            }
            return Ok(answer.get("arguments").cloned().unwrap_or(Value::Null));
        }
        Err(ClientError::Parse("session refused".into()))
    }

    async fn session(&self) -> ClientResult<(String, i64)> {
        #[derive(Deserialize)]
        struct Session {
            #[serde(default)]
            version: String,
            #[serde(default, rename = "rpc-version")]
            rpc_version: i64,
            #[serde(default, rename = "download-dir")]
            download_dir: String,
        }
        let session: Session = serde_json::from_value(self.call("session-get", json!({})).await?)
            .map_err(|e| ClientError::Parse(e.to_string()))?;
        let numbers = major_minor(&session.version);
        if let Some(version) = numbers
            && version < MIN_VERSION
        {
            return Err(ClientError::TooOld(session.version));
        }
        let labels = numbers.is_some_and(|(major, _)| major >= 4);
        let category = self.config.category.trim();
        let save_path = self
            .config
            .save_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty());
        let download_dir = match save_path {
            Some(path) => Some(path.to_owned()),
            None if !labels && !category.is_empty() && !session.download_dir.is_empty() => {
                Some(join_remote(&session.download_dir, category))
            }
            None => None,
        };
        let mut state = lock(&self.state);
        state.labels = labels;
        state.download_dir = download_dir;
        state.prepared = true;
        Ok((session.version, session.rpc_version))
    }

    async fn prepare(&self) -> ClientResult<()> {
        if !lock(&self.state).prepared {
            self.session().await?;
        }
        Ok(())
    }

    async fn get(&self, hashes: &[String], fields: &[&str]) -> ClientResult<Vec<RawTorrent>> {
        #[derive(Deserialize)]
        struct Torrents {
            #[serde(default)]
            torrents: Vec<RawTorrent>,
        }
        let ids: Vec<String> = hashes.iter().map(|h| h.to_ascii_lowercase()).collect();
        let answer = self
            .call("torrent-get", json!({ "ids": ids, "fields": fields }))
            .await?;
        let torrents: Torrents =
            serde_json::from_value(answer).map_err(|e| ClientError::Parse(e.to_string()))?;
        Ok(torrents.torrents)
    }

    async fn action(&self, method: &str, hash: &str) -> ClientResult<()> {
        self.call(method, json!({ "ids": [hash.to_ascii_lowercase()] }))
            .await?;
        Ok(())
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawTorrent {
    hash_string: String,
    name: String,
    download_dir: String,
    size_when_done: i64,
    left_until_done: i64,
    eta: i64,
    status: i64,
    error: i64,
    percent_done: f64,
    rate_download: i64,
    peers_sending_to_us: i64,
    metadata_percent_complete: Option<f64>,
    labels: Vec<String>,
    files: Vec<RawFile>,
    upload_ratio: Option<f64>,
    rate_upload: Option<i64>,
    peers_getting_from_us: Option<i64>,
    tracker_stats: Vec<RawTracker>,
    file_stats: Vec<RawFileStat>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawTracker {
    announce: String,
    has_announced: bool,
    last_announce_succeeded: bool,
    last_announce_result: String,
    /// -1 when unknown.
    seeder_count: Option<i64>,
    leecher_count: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawFile {
    name: String,
    length: i64,
    bytes_completed: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawFileStat {
    wanted: Option<bool>,
}

const STATUS_FIELDS: &[&str] = &[
    "hashString",
    "name",
    "downloadDir",
    "sizeWhenDone",
    "leftUntilDone",
    "eta",
    "status",
    "error",
    "percentDone",
    "rateDownload",
    "peersSendingToUs",
    "metadataPercentComplete",
    "labels",
    "uploadRatio",
    "rateUpload",
    "peersGettingFromUs",
    "trackerStats",
];

// Transmission status values.
const STOPPED: i64 = 0;
const CHECK_WAIT: i64 = 1;
const CHECK: i64 = 2;
const DOWNLOAD_WAIT: i64 = 3;
const DOWNLOAD: i64 = 4;

/// Maps a Transmission torrent to a [`TransferState`].
fn map_state(torrent: &RawTorrent) -> TransferState {
    if torrent.error == 3 {
        // 3: local error (disk, missing files); 1 and 2 are tracker messages.
        return TransferState::Error;
    }
    if torrent
        .metadata_percent_complete
        .is_some_and(|done| done < 1.0)
    {
        return TransferState::Metadata;
    }
    match torrent.status {
        CHECK_WAIT | CHECK => TransferState::Checking,
        _ if torrent.left_until_done == 0 && torrent.size_when_done > 0 => TransferState::Completed,
        STOPPED => TransferState::Paused,
        DOWNLOAD_WAIT => TransferState::Queued,
        DOWNLOAD if torrent.rate_download == 0 && torrent.peers_sending_to_us == 0 => {
            TransferState::Stalled
        }
        DOWNLOAD => TransferState::Downloading,
        _ => TransferState::Unknown,
    }
}

/// The largest count announced by a tracker: they count the same peers.
fn most(trackers: &[RawTracker], count: impl Fn(&RawTracker) -> Option<i64>) -> Option<i64> {
    trackers.iter().filter_map(|t| known(count(t))).max()
}

fn status_of(torrent: RawTorrent) -> TorrentStatus {
    let state = map_state(&torrent);
    // Transmission replaces ':' in the names written on disk.
    let content_path = (!torrent.download_dir.is_empty())
        .then(|| join_remote(&torrent.download_dir, &torrent.name.replace(':', "_")));
    TorrentStatus {
        hash: torrent.hash_string.to_ascii_lowercase(),
        raw_state: torrent.status.to_string(),
        state,
        name: torrent.name,
        progress: torrent.percent_done.clamp(0.0, 1.0),
        download_speed: torrent.rate_download.max(0),
        eta_seconds: (torrent.eta >= 0).then_some(torrent.eta),
        size: torrent.size_when_done,
        save_path: torrent.download_dir,
        content_path,
        category: torrent.labels.join(", "),
        // -1: not known yet, -2: infinite
        ratio: known_ratio(torrent.upload_ratio),
        upload_speed: known(torrent.rate_upload),
        seeds: known(Some(torrent.peers_sending_to_us)),
        peers: known(torrent.peers_getting_from_us),
        swarm_seeds: most(&torrent.tracker_stats, |tracker| tracker.seeder_count),
        swarm_peers: most(&torrent.tracker_stats, |tracker| tracker.leecher_count),
        stopped: torrent.status == STOPPED,
    }
}

#[async_trait]
impl TorrentClient for Transmission {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stop_after_metadata: false,
            add_stopped: true,
        }
    }

    async fn test(&self) -> ClientResult<ClientInfo> {
        let (version, rpc_version) = self.session().await?;
        Ok(ClientInfo {
            name: "Transmission".into(),
            version,
            api_version: rpc_version.to_string(),
            warnings: Vec::new(),
        })
    }

    async fn ensure_category(&self, _category: &str) -> ClientResult<()> {
        // Labels are given when adding; the sub-folder is chosen by `session`.
        self.prepare().await
    }

    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()> {
        self.prepare().await?;
        // A paused magnet never receives its metadata.
        let paused = options.stopped && !options.stop_after_metadata;
        let mut arguments = json!({ "paused": paused });
        match &source {
            TorrentSource::File { bytes, .. } => arguments["metainfo"] = json!(base64(bytes)),
            TorrentSource::Magnet(link) => arguments["filename"] = json!(link),
        }
        let (labels, download_dir) = {
            let state = lock(&self.state);
            (state.labels, state.download_dir.clone())
        };
        if let Some(dir) = download_dir {
            arguments["download-dir"] = json!(dir);
        }
        if labels {
            let mut list: Vec<String> = Vec::new();
            for label in std::iter::once(&options.category).chain(&options.tags) {
                if !label.is_empty() && !list.contains(label) {
                    list.push(label.clone());
                }
            }
            if !list.is_empty() {
                arguments["labels"] = json!(list);
            }
        }
        let answer = self.call("torrent-add", arguments).await?;
        if answer.get("torrent-added").is_none() && answer.get("torrent-duplicate").is_none() {
            return Err(ClientError::AddFailed);
        }
        Ok(())
    }

    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>> {
        let torrents = self
            .get(&[hash.to_owned()], &["hashString", "files", "fileStats"])
            .await?;
        let Some(torrent) = torrents.into_iter().next() else {
            return Ok(Vec::new());
        };
        Ok(torrent
            .files
            .into_iter()
            .enumerate()
            .map(|(index, file)| {
                let wanted = torrent
                    .file_stats
                    .get(index)
                    .and_then(|stat| stat.wanted)
                    .unwrap_or(true);
                TorrentFile {
                    index,
                    name: file.name.replace('\\', "/"),
                    size: file.length,
                    progress: if file.length > 0 {
                        (file.bytes_completed as f64 / file.length as f64).clamp(0.0, 1.0)
                    } else {
                        1.0
                    },
                    priority: i64::from(wanted),
                }
            })
            .collect())
    }

    async fn trackers(&self, hash: &str) -> ClientResult<Vec<Tracker>> {
        let torrents = self
            .get(&[hash.to_owned()], &["hashString", "trackerStats"])
            .await?;
        Ok(torrents
            .into_iter()
            .flat_map(|torrent| torrent.tracker_stats)
            .map(|raw| {
                let mut tracker = Tracker::new(&raw.announce);
                if !raw.has_announced {
                    tracker.state = Some(TrackerState::Waiting);
                } else if raw.last_announce_succeeded {
                    tracker.state = Some(TrackerState::Working);
                } else {
                    tracker.failed(&raw.last_announce_result);
                }
                tracker.seeds = known(raw.seeder_count);
                tracker.peers = known(raw.leecher_count);
                tracker
            })
            .collect())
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
        let field = if priority == 0 {
            "files-unwanted"
        } else {
            "files-wanted"
        };
        let mut arguments = json!({ "ids": [hash.to_ascii_lowercase()] });
        arguments[field] = json!(indexes);
        self.call("torrent-set", arguments).await?;
        Ok(())
    }

    async fn start(&self, hash: &str) -> ClientResult<()> {
        self.action("torrent-start", hash).await
    }

    async fn stop(&self, hash: &str) -> ClientResult<()> {
        self.action("torrent-stop", hash).await
    }

    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .get(hashes, STATUS_FIELDS)
            .await?
            .into_iter()
            .map(status_of)
            .collect())
    }

    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()> {
        self.call(
            "torrent-remove",
            json!({ "ids": [hash.to_ascii_lowercase()], "delete-local-data": delete_files }),
        )
        .await?;
        Ok(())
    }

    fn can_seed(&self) -> bool {
        true
    }

    async fn seed_existing(&self, request: &SeedRequest) -> ClientResult<()> {
        seed::run(self, request).await
    }
}

#[async_trait]
impl SeedSteps for Transmission {
    async fn add_paused(&self, request: &SeedRequest) -> ClientResult<()> {
        self.prepare().await?;
        let mut arguments = json!({
            "paused": true,
            "metainfo": base64(&request.file),
            "download-dir": request.save_path,
        });
        if lock(&self.state).labels {
            arguments["labels"] = json!([SEED_CATEGORY, request.tag]);
        }
        let answer = self.call("torrent-add", arguments).await?;
        if answer.get("torrent-duplicate").is_some() {
            return Err(ClientError::AlreadyThere);
        }
        if answer.get("torrent-added").is_none() {
            return Err(ClientError::AddFailed);
        }
        Ok(())
    }

    async fn recheck(&self, hash: &str) -> ClientResult<()> {
        self.action("torrent-verify", hash).await
    }

    fn is_checking(&self, raw_state: &str) -> bool {
        raw_state == CHECK_WAIT.to_string() || raw_state == CHECK.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientKind;
    use crate::test_server::{Response, Server};

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn config(url: &str) -> ClientConfig {
        ClientConfig {
            kind: ClientKind::Transmission,
            url: url.to_owned(),
            username: Some("alice".into()),
            password: Some("secret".into()),
            category: "gamedweller".into(),
            save_path: None,
        }
    }

    #[test]
    fn rpc_address() {
        let url = |a: &str| rpc_url(a).unwrap().to_string();
        assert_eq!(
            url("http://127.0.0.1:9091"),
            "http://127.0.0.1:9091/transmission/rpc"
        );
        assert_eq!(
            url("http://127.0.0.1:9091/"),
            "http://127.0.0.1:9091/transmission/rpc"
        );
        assert_eq!(
            url("http://nas:9091/transmission/web/"),
            "http://nas:9091/transmission/rpc"
        );
        assert_eq!(url("http://nas/tr/rpc"), "http://nas/tr/rpc");
        assert_eq!(major_minor("4.0.5 (a6fe2a64aa)"), Some((4, 0)));
        assert_eq!(major_minor("2.94"), Some((2, 94)));
    }

    /// Transmission 4: session id renewal, label, paused add and file wishes.
    fn handler(request: &crate::test_server::Request) -> Response {
        if request.header(SESSION_HEADER) != Some("sid-1") {
            return Response::status(409).with_header(SESSION_HEADER, "sid-1");
        }
        if request.header("authorization") != Some("Basic YWxpY2U6c2VjcmV0") {
            return Response::status(401);
        }
        let body = request.json();
        let method = body["method"].as_str().unwrap_or_default();
        let arguments = match method {
            "session-get" => json!({
                "version": "4.0.6 (38c164933e)", "rpc-version": 18, "download-dir": "/downloads"
            }),
            "torrent-add" => json!({ "torrent-added": { "hashString": HASH, "id": 1 } }),
            "torrent-get" => json!({ "torrents": [{
                "hashString": HASH, "name": "Game: Deluxe", "downloadDir": "/downloads",
                "sizeWhenDone": 1000, "leftUntilDone": 400, "isFinished": false, "eta": 30,
                "status": 4, "error": 0, "percentDone": 0.6, "rateDownload": 2048,
                "peersSendingToUs": 3, "metadataPercentComplete": 1, "labels": ["gamedweller"],
                "files": [
                    { "name": "Game/setup.exe", "length": 900, "bytesCompleted": 450 },
                    { "name": "Game/readme.txt.lnk", "length": 100, "bytesCompleted": 0 }
                ],
                "fileStats": [{ "wanted": true }, { "wanted": false }]
            }]}),
            _ => json!({}),
        };
        Response::json(json!({ "result": "success", "arguments": arguments }))
    }

    #[tokio::test]
    async fn add_stopped_files_and_status() {
        let server = Server::start(handler).await;
        let client = Transmission::new(config(&server.url)).unwrap();
        let info = client.test().await.unwrap();
        assert_eq!(info.version, "4.0.6 (38c164933e)");
        assert_eq!(info.api_version, "18");

        let options = AddOptions {
            category: "gamedweller".into(),
            tags: vec!["gamedweller".into()],
            stopped: true,
            stop_after_metadata: false,
            info_hash: Some(HASH.into()),
        };
        let file = TorrentSource::File {
            name: "game.torrent".into(),
            bytes: b"d4:infoe".to_vec(),
        };
        client.add(file, &options).await.unwrap();
        client.set_file_priority(HASH, &[1], 0).await.unwrap();
        client.start(HASH).await.unwrap();

        let files = client.files(HASH).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].priority, 0);
        assert!((files[0].progress - 0.5).abs() < 1e-9);

        let statuses = client.statuses(&[HASH.to_uppercase()]).await.unwrap();
        assert_eq!(statuses[0].hash, HASH);
        assert_eq!(statuses[0].state, TransferState::Downloading);
        assert_eq!(
            statuses[0].content_path.as_deref(),
            Some("/downloads/Game_ Deluxe")
        );
        assert_eq!(statuses[0].category, "gamedweller");

        let calls: Vec<Value> = server
            .requests()
            .iter()
            .filter(|r| r.header(SESSION_HEADER).is_some())
            .map(|r| r.json())
            .collect();
        let add = calls.iter().find(|c| c["method"] == "torrent-add").unwrap();
        assert_eq!(add["arguments"]["paused"], json!(true));
        assert_eq!(add["arguments"]["metainfo"], json!("ZDQ6aW5mb2U="));
        // Transmission 4: one label, no sub-folder.
        assert_eq!(add["arguments"]["labels"], json!(["gamedweller"]));
        assert!(add["arguments"].get("download-dir").is_none());
        let set = calls.iter().find(|c| c["method"] == "torrent-set").unwrap();
        assert_eq!(set["arguments"]["files-unwanted"], json!([1]));
        assert!(calls.iter().any(|c| c["method"] == "torrent-start"));
    }

    #[tokio::test]
    async fn old_versions_use_a_sub_folder_and_magnets_start() {
        let server = Server::start(|request| {
            if request.header(SESSION_HEADER).is_none() {
                return Response::status(409).with_header(SESSION_HEADER, "s");
            }
            let arguments = match request.json()["method"].as_str() {
                Some("session-get") => {
                    json!({ "version": "3.00 (bb6b5a062e)", "rpc-version": 16, "download-dir": "D:\\Torrents" })
                }
                Some("torrent-add") => json!({ "torrent-duplicate": { "hashString": HASH } }),
                _ => json!({}),
            };
            Response::json(json!({ "result": "success", "arguments": arguments }))
        })
        .await;
        let client = Transmission::new(ClientConfig {
            username: None,
            password: None,
            ..config(&server.url)
        })
        .unwrap();
        assert!(!client.capabilities().stop_after_metadata);
        let options = AddOptions {
            category: "gamedweller".into(),
            tags: Vec::new(),
            stopped: false,
            stop_after_metadata: true,
            info_hash: Some(HASH.into()),
        };
        client
            .add(
                TorrentSource::Magnet(format!("magnet:?xt=urn:btih:{HASH}")),
                &options,
            )
            .await
            .unwrap();
        let add = server
            .requests()
            .into_iter()
            .map(|r| r.json())
            .find(|c| c["method"] == "torrent-add")
            .unwrap();
        assert_eq!(add["arguments"]["paused"], json!(false));
        assert_eq!(
            add["arguments"]["download-dir"],
            json!("D:\\Torrents\\gamedweller")
        );
        assert!(add["arguments"].get("labels").is_none());
        assert!(
            server
                .requests()
                .iter()
                .all(|r| r.header("authorization").is_none())
        );
    }

    #[tokio::test]
    async fn errors_are_explained() {
        let forbidden = Server::start(|_| Response::status(403)).await;
        let client = Transmission::new(config(&forbidden.url)).unwrap();
        assert_eq!(client.test().await.map(|_| ()), Err(ClientError::Whitelist));
        let wrong = Server::start(|_| Response::status(404)).await;
        let client = Transmission::new(config(&wrong.url)).unwrap();
        assert!(matches!(client.test().await, Err(ClientError::NotFound(_))));
        let old = Server::start(|request| {
            if request.header(SESSION_HEADER).is_none() {
                return Response::status(409).with_header(SESSION_HEADER, "s");
            }
            Response::json(json!({ "result": "success", "arguments": { "version": "2.33" } }))
        })
        .await;
        let client = Transmission::new(config(&old.url)).unwrap();
        assert_eq!(
            client.test().await.map(|_| ()),
            Err(ClientError::TooOld("2.33".into()))
        );
    }

    #[test]
    fn states() {
        let torrent = |status: i64, left: i64, rate: i64| RawTorrent {
            status,
            left_until_done: left,
            size_when_done: 100,
            rate_download: rate,
            metadata_percent_complete: Some(1.0),
            ..RawTorrent::default()
        };
        assert_eq!(map_state(&torrent(STOPPED, 50, 0)), TransferState::Paused);
        assert_eq!(map_state(&torrent(STOPPED, 0, 0)), TransferState::Completed);
        assert_eq!(map_state(&torrent(6, 0, 0)), TransferState::Completed);
        assert_eq!(map_state(&torrent(DOWNLOAD, 50, 0)), TransferState::Stalled);
        assert_eq!(
            map_state(&torrent(DOWNLOAD, 50, 10)),
            TransferState::Downloading
        );
        assert_eq!(
            map_state(&torrent(DOWNLOAD_WAIT, 50, 0)),
            TransferState::Queued
        );
        assert_eq!(map_state(&torrent(CHECK, 50, 0)), TransferState::Checking);
        let metadata = RawTorrent {
            metadata_percent_complete: Some(0.0),
            ..torrent(DOWNLOAD, 0, 0)
        };
        assert_eq!(map_state(&metadata), TransferState::Metadata);
        let error = RawTorrent {
            error: 3,
            ..torrent(DOWNLOAD, 50, 0)
        };
        assert_eq!(map_state(&error), TransferState::Error);
    }
}
