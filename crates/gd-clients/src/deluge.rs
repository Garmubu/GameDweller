//! Deluge connector (web interface JSON-RPC), ported from cinearr (itself a port of Radarr's
//! `DelugeProxy`).
//!
//! - Session: `auth.login` with the password of the web interface, then `web.connected` and,
//!   when needed, `web.connect` to a daemon (the local one first).
//! - Added stopped: `add_paused`. Deluge cannot stop a magnet once its metadata is known:
//!   the transfer starts and GameDweller stops it as soon as the file list is known.
//! - Category: a label of the Label plugin (lower case), a warning when it is disabled.
//! - File priority: the whole `file_priorities` list through `core.set_torrent_options`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use gd_common::sync::lock;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use url::Url;

use crate::error::{ClientError, ClientResult};
use crate::http::{self, base64, join_remote};
use crate::seed::{self, SEED_CATEGORY, SeedRequest, SeedSteps};
use crate::tracker::{known, known_ratio};
use crate::{
    AddOptions, Capabilities, ClientConfig, ClientInfo, TorrentClient, TorrentFile, TorrentSource,
    TorrentStatus, Tracker, TrackerState, TransferState,
};

/// Warning code: the Label plugin is disabled.
pub const WARNING_LABEL_PLUGIN: &str = "deluge_label_plugin";

#[derive(Debug, Default)]
struct State {
    authenticated: bool,
    prepared: bool,
    /// Label to set (`None`: Label plugin unavailable).
    label: Option<String>,
    /// Deluge 2 (file priorities 0–7, "normal" is 4).
    version_2: bool,
}

pub struct Deluge {
    http: reqwest::Client,
    url: Url,
    config: ClientConfig,
    id: AtomicU64,
    state: Mutex<State>,
}

/// Error object of a JSON-RPC answer.
#[derive(Debug, Deserialize)]
struct RpcError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    code: i64,
}

/// Address of the JSON-RPC endpoint (`<web interface>/json`).
pub fn json_url(address: &str) -> ClientResult<Url> {
    let base = http::parse_base(address)?;
    let path = http::trimmed_path(&base, &["/json"]);
    Ok(http::with_path(&base, &format!("{path}/json")))
}

impl Deluge {
    pub fn new(config: ClientConfig) -> ClientResult<Self> {
        Ok(Self {
            http: http::client()?,
            url: json_url(&config.url)?,
            config,
            id: AtomicU64::new(0),
            state: Mutex::new(State::default()),
        })
    }

    /// One JSON-RPC call: result, or the error reported by Deluge.
    async fn raw(&self, method: &str, params: Value) -> ClientResult<Result<Value, RpcError>> {
        let id = self.id.fetch_add(1, Ordering::Relaxed) + 1;
        let response = self
            .http
            .post(self.url.clone())
            .header("Accept", "application/json")
            .json(&json!({ "method": method, "params": params, "id": id }))
            .send()
            .await?;
        let answer: Value = http::check(response)?
            .json()
            .await
            .map_err(|e| ClientError::Parse(e.without_url().to_string()))?;
        match answer.get("error").filter(|error| !error.is_null()) {
            Some(error) => Ok(Err(serde_json::from_value(error.clone()).unwrap_or_else(
                |_| RpcError {
                    message: error.to_string(),
                    code: 0,
                },
            ))),
            None => Ok(Ok(answer.get("result").cloned().unwrap_or(Value::Null))),
        }
    }

    async fn login(&self) -> ClientResult<()> {
        if lock(&self.state).authenticated {
            return Ok(());
        }
        let password = self.config.password.clone().unwrap_or_default();
        match self.raw("auth.login", json!([password])).await? {
            Ok(Value::Bool(true)) => {}
            _ => return Err(ClientError::Auth),
        }
        self.connect_daemon().await?;
        lock(&self.state).authenticated = true;
        Ok(())
    }

    async fn connect_daemon(&self) -> ClientResult<()> {
        if let Ok(Value::Bool(true)) = self.raw("web.connected", json!([])).await? {
            return Ok(());
        }
        let hosts = match self.raw("web.get_hosts", json!([])).await? {
            Ok(Value::Array(hosts)) => hosts,
            _ => Vec::new(),
        };
        // Hosts are [id, address, port, …]: the local daemon first.
        let local = hosts.iter().find(|host| {
            matches!(
                host.get(1).and_then(Value::as_str),
                Some("127.0.0.1" | "localhost")
            )
        });
        let Some(id) = local
            .or(hosts.first())
            .and_then(|host| host.get(0))
            .cloned()
        else {
            return Err(ClientError::NoDaemon);
        };
        match self.raw("web.connect", json!([id])).await? {
            Ok(_) => Ok(()),
            Err(error) => Err(ClientError::Rpc(error.message)),
        }
    }

    /// Calls a method, logging in again once when the session expired.
    async fn call(&self, method: &str, params: Value) -> ClientResult<Value> {
        for attempt in 0..2 {
            self.login().await?;
            match self.raw(method, params.clone()).await? {
                Ok(result) => return Ok(result),
                // 1: not authenticated; 2: unknown method / session timeout.
                Err(error) if attempt == 0 && matches!(error.code, 1 | 2) => {
                    lock(&self.state).authenticated = false;
                }
                Err(error) => return Err(ClientError::Rpc(error.message)),
            }
        }
        Err(ClientError::Auth)
    }

    async fn prepare(&self) -> ClientResult<()> {
        if !lock(&self.state).prepared {
            self.test().await?;
        }
        Ok(())
    }

    async fn status(&self, hash: &str, fields: &[&str]) -> ClientResult<Map<String, Value>> {
        match self
            .call(
                "core.get_torrent_status",
                json!([hash.to_ascii_lowercase(), fields]),
            )
            .await?
        {
            Value::Object(map) => Ok(map),
            _ => Ok(Map::new()),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawTorrent {
    hash: String,
    name: String,
    state: String,
    /// Percent.
    progress: f64,
    eta: f64,
    is_finished: bool,
    save_path: String,
    total_wanted: i64,
    total_size: i64,
    download_payload_rate: f64,
    num_seeds: i64,
    label: String,
    ratio: Option<f64>,
    upload_payload_rate: Option<f64>,
    /// Connected, without the seeds.
    num_peers: Option<i64>,
    /// Announced by the trackers, -1 when unknown.
    total_seeds: Option<i64>,
    total_peers: Option<i64>,
}

const STATUS_FIELDS: &[&str] = &[
    "hash",
    "name",
    "state",
    "progress",
    "eta",
    "is_finished",
    "save_path",
    "total_wanted",
    "total_size",
    "download_payload_rate",
    "num_seeds",
    "label",
    "ratio",
    "upload_payload_rate",
    "num_peers",
    "total_seeds",
    "total_peers",
];

/// Maps a Deluge torrent to a [`TransferState`].
fn map_state(torrent: &RawTorrent) -> TransferState {
    match torrent.state.as_str() {
        "Error" => TransferState::Error,
        _ if torrent.total_size == 0 => TransferState::Metadata,
        "Checking" | "Allocating" | "Moving" => TransferState::Checking,
        _ if torrent.is_finished || torrent.progress >= 100.0 => TransferState::Completed,
        "Seeding" => TransferState::Completed,
        "Queued" => TransferState::Queued,
        "Paused" => TransferState::Paused,
        "Downloading" if torrent.download_payload_rate <= 0.0 && torrent.num_seeds == 0 => {
            TransferState::Stalled
        }
        "Downloading" => TransferState::Downloading,
        _ => TransferState::Unknown,
    }
}

fn status_of(hash: &str, torrent: RawTorrent) -> TorrentStatus {
    let state = map_state(&torrent);
    let content_path =
        (!torrent.save_path.is_empty()).then(|| join_remote(&torrent.save_path, &torrent.name));
    TorrentStatus {
        hash: if torrent.hash.is_empty() {
            hash.to_ascii_lowercase()
        } else {
            torrent.hash.to_ascii_lowercase()
        },
        state,
        stopped: torrent.state == "Paused",
        ratio: known_ratio(torrent.ratio),
        upload_speed: known(torrent.upload_payload_rate.map(|rate| rate as i64)),
        seeds: known(Some(torrent.num_seeds)),
        peers: known(torrent.num_peers),
        swarm_seeds: known(torrent.total_seeds),
        swarm_peers: known(torrent.total_peers),
        raw_state: torrent.state,
        name: torrent.name,
        progress: (torrent.progress / 100.0).clamp(0.0, 1.0),
        download_speed: torrent.download_payload_rate.max(0.0) as i64,
        eta_seconds: (torrent.eta > 0.0).then_some(torrent.eta as i64),
        size: if torrent.total_wanted > 0 {
            torrent.total_wanted
        } else {
            torrent.total_size
        },
        save_path: torrent.save_path,
        content_path,
        category: torrent.label,
    }
}

#[async_trait]
impl TorrentClient for Deluge {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stop_after_metadata: false,
            add_stopped: true,
        }
    }

    async fn test(&self) -> ClientResult<ClientInfo> {
        lock(&self.state).authenticated = false;
        let methods: Vec<String> =
            serde_json::from_value(self.call("system.listMethods", json!([])).await?)
                .unwrap_or_default();
        let label_plugin = methods.iter().any(|m| m.starts_with("label."));
        let version_method = if methods.iter().any(|m| m == "daemon.get_version") {
            "daemon.get_version"
        } else {
            "daemon.info"
        };
        let version = self
            .call(version_method, json!([]))
            .await
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();
        let mut warnings = Vec::new();
        let wanted = self.config.category.trim().to_lowercase();
        let label = if wanted.is_empty() {
            None
        } else if !label_plugin {
            warnings.push(WARNING_LABEL_PLUGIN.to_owned());
            None
        } else {
            let labels: Vec<String> =
                serde_json::from_value(self.call("label.get_labels", json!([])).await?)
                    .unwrap_or_default();
            if !labels.contains(&wanted) {
                self.call("label.add", json!([wanted])).await?;
            }
            Some(wanted)
        };
        {
            let mut state = lock(&self.state);
            state.label = label;
            state.version_2 = version.starts_with('2');
            state.prepared = true;
        }
        Ok(ClientInfo {
            name: "Deluge".into(),
            version,
            api_version: String::new(),
            warnings,
        })
    }

    async fn ensure_category(&self, _category: &str) -> ClientResult<()> {
        self.prepare().await
    }

    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()> {
        self.prepare().await?;
        let paused = options.stopped && !options.stop_after_metadata;
        let mut add_options = json!({ "add_paused": paused, "remove_at_ratio": false });
        if let Some(path) = self
            .config
            .save_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            add_options["download_location"] = json!(path);
        }
        let result = match &source {
            TorrentSource::File { name, bytes } => {
                self.call(
                    "core.add_torrent_file",
                    json!([name, base64(bytes), add_options]),
                )
                .await?
            }
            TorrentSource::Magnet(link) => {
                self.call("core.add_torrent_magnet", json!([link, add_options]))
                    .await?
            }
        };
        let hash = result
            .as_str()
            .map(str::to_owned)
            .or_else(|| options.info_hash.clone())
            .ok_or(ClientError::AddFailed)?
            .to_ascii_lowercase();
        let label = lock(&self.state).label.clone();
        if let Some(label) = label
            && let Err(error) = self.call("label.set_torrent", json!([hash, label])).await
        {
            tracing::warn!(%error, "cannot set the Deluge label");
        }
        Ok(())
    }

    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>> {
        #[derive(Deserialize)]
        struct RawFile {
            #[serde(default)]
            index: Option<usize>,
            #[serde(default)]
            path: String,
            #[serde(default)]
            size: i64,
        }
        let status = self
            .status(hash, &["files", "file_priorities", "file_progress"])
            .await?;
        let files: Vec<RawFile> = status
            .get("files")
            .cloned()
            .and_then(|files| serde_json::from_value(files).ok())
            .unwrap_or_default();
        let priorities: Vec<i64> = status
            .get("file_priorities")
            .cloned()
            .and_then(|p| serde_json::from_value(p).ok())
            .unwrap_or_default();
        let progress: Vec<f64> = status
            .get("file_progress")
            .cloned()
            .and_then(|p| serde_json::from_value(p).ok())
            .unwrap_or_default();
        Ok(files
            .into_iter()
            .enumerate()
            .map(|(position, file)| {
                let index = file.index.unwrap_or(position);
                TorrentFile {
                    index,
                    name: file.path.replace('\\', "/"),
                    size: file.size,
                    progress: progress.get(index).copied().unwrap_or(0.0).clamp(0.0, 1.0),
                    priority: priorities.get(index).copied().unwrap_or(1),
                }
            })
            .collect())
    }

    /// Deluge only tells the state of the tracker in use.
    async fn trackers(&self, hash: &str) -> ClientResult<Vec<Tracker>> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Raw {
            trackers: Vec<RawTracker>,
            /// `example.org`
            tracker_host: String,
            /// `Announce OK`, `Error: …`
            tracker_status: String,
            total_seeds: Option<i64>,
            total_peers: Option<i64>,
        }
        #[derive(Deserialize)]
        struct RawTracker {
            url: String,
        }
        let status = self
            .status(
                hash,
                &[
                    "trackers",
                    "tracker_host",
                    "tracker_status",
                    "total_seeds",
                    "total_peers",
                ],
            )
            .await?;
        let raw: Raw = serde_json::from_value(Value::Object(status))
            .map_err(|e| ClientError::Parse(e.to_string()))?;
        Ok(raw
            .trackers
            .iter()
            .map(|RawTracker { url }| {
                let mut tracker = Tracker::new(url);
                let in_use = !raw.tracker_host.is_empty()
                    && Url::parse(url)
                        .ok()
                        .and_then(|url| url.host_str().map(|h| h.ends_with(&raw.tracker_host)))
                        .unwrap_or(false);
                if in_use {
                    tracker.seeds = known(raw.total_seeds);
                    tracker.peers = known(raw.total_peers);
                    if let Some(error) = raw.tracker_status.strip_prefix("Error: ") {
                        tracker.failed(error);
                    } else if raw.tracker_status.contains("OK") {
                        tracker.state = Some(TrackerState::Working);
                    } else {
                        tracker.state = Some(TrackerState::Waiting);
                    }
                }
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
        let status = self.status(hash, &["file_priorities"]).await?;
        let mut priorities: Vec<i64> = status
            .get("file_priorities")
            .cloned()
            .and_then(|p| serde_json::from_value(p).ok())
            .unwrap_or_default();
        let normal = if lock(&self.state).version_2 { 4 } else { 1 };
        let value = if priority == 0 { 0 } else { normal };
        for &index in indexes {
            if let Some(slot) = priorities.get_mut(index) {
                *slot = value;
            }
        }
        self.call(
            "core.set_torrent_options",
            json!([[hash.to_ascii_lowercase()], { "file_priorities": priorities }]),
        )
        .await?;
        Ok(())
    }

    async fn start(&self, hash: &str) -> ClientResult<()> {
        self.call("core.resume_torrent", json!([[hash.to_ascii_lowercase()]]))
            .await?;
        Ok(())
    }

    async fn stop(&self, hash: &str) -> ClientResult<()> {
        self.call("core.pause_torrent", json!([[hash.to_ascii_lowercase()]]))
            .await?;
        Ok(())
    }

    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: Vec<String> = hashes.iter().map(|h| h.to_ascii_lowercase()).collect();
        let result = self
            .call(
                "core.get_torrents_status",
                json!([{ "id": wanted }, STATUS_FIELDS]),
            )
            .await?;
        let Value::Object(map) = result else {
            return Ok(Vec::new());
        };
        Ok(map
            .into_iter()
            .filter(|(hash, _)| wanted.contains(&hash.to_ascii_lowercase()))
            .filter_map(|(hash, value)| {
                let torrent: RawTorrent = serde_json::from_value(value).ok()?;
                Some(status_of(&hash, torrent))
            })
            .collect())
    }

    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()> {
        self.call(
            "core.remove_torrent",
            json!([hash.to_ascii_lowercase(), delete_files]),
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
impl SeedSteps for Deluge {
    async fn add_paused(&self, request: &SeedRequest) -> ClientResult<()> {
        self.prepare().await?;
        // `move_completed` off: the files of the source must never be moved
        let options = json!({
            "add_paused": true,
            "remove_at_ratio": false,
            "move_completed": false,
            "download_location": request.save_path,
        });
        self.call(
            "core.add_torrent_file",
            json!([request.file_name, base64(&request.file), options]),
        )
        .await?;
        // the Label plugin is there when a label was set up for the downloads
        if lock(&self.state).label.is_some() {
            let known: Vec<String> =
                serde_json::from_value(self.call("label.get_labels", json!([])).await?)
                    .unwrap_or_default();
            if !known.iter().any(|label| label == SEED_CATEGORY) {
                self.call("label.add", json!([SEED_CATEGORY])).await?;
            }
            if let Err(error) = self
                .call("label.set_torrent", json!([request.hash, SEED_CATEGORY]))
                .await
            {
                tracing::warn!(%error, "cannot set the Deluge label");
            }
        }
        Ok(())
    }

    async fn recheck(&self, hash: &str) -> ClientResult<()> {
        self.call("core.force_recheck", json!([[hash]])).await?;
        Ok(())
    }

    fn is_checking(&self, raw_state: &str) -> bool {
        matches!(raw_state, "Checking" | "Allocating")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientKind;
    use crate::test_server::{Request, Response, Server};

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn config(url: &str) -> ClientConfig {
        ClientConfig {
            kind: ClientKind::Deluge,
            url: url.to_owned(),
            username: None,
            password: Some("deluge".into()),
            category: "GameDweller".into(),
            save_path: Some("D:\\Jeux\\Torrents".into()),
        }
    }

    fn rpc(request: &Request, label_plugin: bool) -> Response {
        let body = request.json();
        let id = body["id"].clone();
        let ok =
            |result: Value| Response::json(json!({ "result": result, "error": null, "id": id }));
        match body["method"].as_str().unwrap_or_default() {
            "auth.login" => ok(json!(body["params"][0] == "deluge")),
            "web.connected" => ok(json!(false)),
            "web.get_hosts" => ok(json!([
                ["remote", "10.0.0.2", 58846, "Online"],
                ["local", "127.0.0.1", 58846, "Online"]
            ])),
            "web.connect" => ok(json!(["core.add_torrent_file"])),
            "system.listMethods" => {
                let mut methods = vec!["daemon.get_version", "core.add_torrent_file"];
                if label_plugin {
                    methods.push("label.add");
                }
                ok(json!(methods))
            }
            "daemon.get_version" => ok(json!("2.1.1")),
            "label.get_labels" => ok(json!([])),
            "core.add_torrent_file" | "core.add_torrent_magnet" => ok(json!(HASH)),
            "core.get_torrent_status" => ok(json!({
                "files": [
                    { "index": 0, "path": "Game/setup.exe", "size": 900, "offset": 0 },
                    { "index": 1, "path": "Game/readme.txt.lnk", "size": 100, "offset": 900 }
                ],
                "file_priorities": [4, 4],
                "file_progress": [0.5, 0.0]
            })),
            "core.get_torrents_status" => ok(json!({
                "0123456789abcdef0123456789abcdef01234567": {
                    "hash": HASH, "name": "Game", "state": "Downloading", "progress": 42.0,
                    "eta": 60, "is_finished": false, "save_path": "D:\\Jeux\\Torrents",
                    "total_wanted": 900, "total_size": 1000, "download_payload_rate": 1024.0,
                    "num_seeds": 2, "label": "gamedweller"
                },
                "ffffffffffffffffffffffffffffffffffffffff": { "state": "Seeding" }
            })),
            _ => ok(Value::Null),
        }
    }

    #[tokio::test]
    async fn session_label_and_file_priorities() {
        let server = Server::start(|request| rpc(request, true)).await;
        let client = Deluge::new(config(&server.url)).unwrap();
        let info = client.test().await.unwrap();
        assert_eq!(info.version, "2.1.1");
        assert!(info.warnings.is_empty());

        let options = AddOptions {
            category: "gamedweller".into(),
            tags: Vec::new(),
            stopped: true,
            stop_after_metadata: false,
            info_hash: Some(HASH.into()),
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
        let files = client.files(HASH).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].name, "Game/readme.txt.lnk");
        client.set_file_priority(HASH, &[1], 0).await.unwrap();
        client.start(HASH).await.unwrap();
        let statuses = client.statuses(&[HASH.to_uppercase()]).await.unwrap();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].state, TransferState::Downloading);
        assert!((statuses[0].progress - 0.42).abs() < 1e-9);
        assert_eq!(statuses[0].size, 900);
        assert_eq!(
            statuses[0].content_path.as_deref(),
            Some("D:\\Jeux\\Torrents\\Game")
        );

        let calls: Vec<Value> = server.requests().iter().map(Request::json).collect();
        let method = |name: &str| calls.iter().find(|c| c["method"] == name).cloned().unwrap();
        assert_eq!(method("web.connect")["params"], json!(["local"]));
        assert_eq!(method("label.add")["params"], json!(["gamedweller"]));
        let add = method("core.add_torrent_file");
        assert_eq!(add["params"][1], json!("ZDQ6aW5mb2U="));
        assert_eq!(add["params"][2]["add_paused"], json!(true));
        assert_eq!(
            add["params"][2]["download_location"],
            json!("D:\\Jeux\\Torrents")
        );
        assert_eq!(
            method("label.set_torrent")["params"],
            json!([HASH, "gamedweller"])
        );
        assert_eq!(
            method("core.set_torrent_options")["params"],
            json!([[HASH], { "file_priorities": [4, 0] }])
        );
        assert_eq!(method("core.resume_torrent")["params"], json!([[HASH]]));
    }

    #[tokio::test]
    async fn missing_label_plugin_and_bad_password() {
        let server = Server::start(|request| rpc(request, false)).await;
        let client = Deluge::new(config(&server.url)).unwrap();
        let info = client.test().await.unwrap();
        assert_eq!(info.warnings, [WARNING_LABEL_PLUGIN]);
        let refused = Deluge::new(ClientConfig {
            password: Some("wrong".into()),
            ..config(&server.url)
        })
        .unwrap();
        assert_eq!(refused.test().await.map(|_| ()), Err(ClientError::Auth));
    }

    #[tokio::test]
    async fn no_daemon_is_reported() {
        let server = Server::start(|request| {
            let body = request.json();
            let result = match body["method"].as_str().unwrap_or_default() {
                "auth.login" => json!(true),
                "web.connected" => json!(false),
                _ => json!([]),
            };
            Response::json(json!({ "result": result, "error": null, "id": body["id"] }))
        })
        .await;
        let client = Deluge::new(config(&server.url)).unwrap();
        assert_eq!(client.test().await.map(|_| ()), Err(ClientError::NoDaemon));
    }

    #[test]
    fn states_and_address() {
        assert_eq!(
            json_url("http://127.0.0.1:8112/").unwrap().as_str(),
            "http://127.0.0.1:8112/json"
        );
        assert_eq!(
            json_url("http://nas/deluge/json").unwrap().as_str(),
            "http://nas/deluge/json"
        );
        let torrent = |state: &str, size: i64, rate: f64| RawTorrent {
            state: state.into(),
            total_size: size,
            download_payload_rate: rate,
            ..RawTorrent::default()
        };
        assert_eq!(
            map_state(&torrent("Downloading", 0, 0.0)),
            TransferState::Metadata
        );
        assert_eq!(
            map_state(&torrent("Downloading", 10, 0.0)),
            TransferState::Stalled
        );
        assert_eq!(
            map_state(&torrent("Downloading", 10, 5.0)),
            TransferState::Downloading
        );
        assert_eq!(
            map_state(&torrent("Paused", 10, 0.0)),
            TransferState::Paused
        );
        assert_eq!(
            map_state(&torrent("Seeding", 10, 0.0)),
            TransferState::Completed
        );
        assert_eq!(
            map_state(&torrent("Checking", 10, 0.0)),
            TransferState::Checking
        );
        assert_eq!(
            map_state(&torrent("Queued", 10, 0.0)),
            TransferState::Queued
        );
        assert_eq!(map_state(&torrent("Error", 10, 0.0)), TransferState::Error);
    }
}
