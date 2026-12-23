//! µTorrent connector (Web UI API), ported from cinearr (itself a port of Radarr's
//! `UTorrentProxy`).
//!
//! - Session: a token read from `/gui/token.html` (with the `GUID` cookie), sent with every
//!   request; a refused token is read again once.
//! - µTorrent cannot add a torrent stopped: it is stopped right after being added, and a
//!   magnet is stopped by GameDweller as soon as its file list is known.
//! - Category: the `label` property (`setprops`).
//! - File priority: `setprio` (0 = do not download).

use std::sync::Mutex;

use async_trait::async_trait;
use gd_common::files::base_name;
use gd_common::sync::lock;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::error::{ClientError, ClientResult};
use crate::http::{self, join_remote};
use crate::tracker::{known, known_ratio};
use crate::{
    AddOptions, Capabilities, ClientConfig, ClientInfo, TorrentClient, TorrentFile, TorrentSource,
    TorrentStatus, Tracker, TransferState,
};

#[derive(Debug, Default)]
struct State {
    token: Option<String>,
}

pub struct UTorrent {
    http: reqwest::Client,
    /// `…/gui/`.
    gui: Url,
    config: ClientConfig,
    state: Mutex<State>,
}

/// Address of the Web UI API (`<address>/gui/`).
pub fn gui_url(address: &str) -> ClientResult<Url> {
    let base = http::parse_base(address)?;
    let path = http::trimmed_path(&base, &["/gui"]);
    Ok(http::with_path(&base, &format!("{path}/gui/")))
}

/// Reads the token of `token.html` (`<div id='token' …>…</div>`).
pub fn parse_token(html: &str) -> Option<String> {
    let start = html
        .find("id='token'")
        .or_else(|| html.find("id=\"token\""))?;
    let rest = &html[start..];
    let open = rest.find('>')?;
    let rest = &rest[open + 1..];
    let close = rest.find('<')?;
    let token = rest[..close].trim();
    (!token.is_empty()).then(|| token.to_owned())
}

impl UTorrent {
    pub fn new(config: ClientConfig) -> ClientResult<Self> {
        Ok(Self {
            http: http::client()?,
            gui: gui_url(&config.url)?,
            config,
            state: Mutex::new(State::default()),
        })
    }

    fn credentials(&self) -> (String, String) {
        (
            self.config.username.clone().unwrap_or_default(),
            self.config.password.clone().unwrap_or_default(),
        )
    }

    async fn token(&self) -> ClientResult<String> {
        if let Some(token) = lock(&self.state).token.clone() {
            return Ok(token);
        }
        let url = self
            .gui
            .join("token.html")
            .map_err(|e| ClientError::Invalid(e.to_string()))?;
        let (username, password) = self.credentials();
        let response = self
            .http
            .get(url)
            .basic_auth(username, Some(password))
            .send()
            .await?;
        let html = http::check(response)?.text().await?;
        let token = parse_token(&html)
            .ok_or_else(|| ClientError::Parse("Web UI token not found".into()))?;
        lock(&self.state).token = Some(token.clone());
        Ok(token)
    }

    /// Calls the API with ordered parameters (µTorrent reads repeated `s`/`v` and `f`
    /// positionally); `upload` is posted as `torrent_file`.
    async fn request(
        &self,
        params: &[(&str, String)],
        upload: Option<(&str, &[u8])>,
    ) -> ClientResult<Value> {
        for attempt in 0..2 {
            let token = self.token().await?;
            let mut url = self.gui.clone();
            {
                let mut query = url.query_pairs_mut();
                query.append_pair("token", &token);
                for (name, value) in params {
                    query.append_pair(name, value);
                }
            }
            let (username, password) = self.credentials();
            let request = match upload {
                Some((name, bytes)) => {
                    let part = Part::bytes(bytes.to_vec())
                        .file_name(name.to_owned())
                        .mime_str("application/x-bittorrent")
                        .map_err(|e| ClientError::Invalid(e.to_string()))?;
                    self.http
                        .post(url)
                        .multipart(Form::new().part("torrent_file", part))
                }
                None => self.http.get(url),
            };
            let response = request
                .basic_auth(username, Some(password))
                .header("Cache-Control", "no-cache")
                .send()
                .await?;
            // An expired token answers 400 (or 401 after a restart of µTorrent).
            if attempt == 0 && matches!(response.status().as_u16(), 400 | 401) {
                lock(&self.state).token = None;
                continue;
            }
            let text = http::check(response)?.text().await?;
            let answer: Value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).map_err(|e| ClientError::Parse(e.to_string()))?
            };
            if let Some(error) = answer.get("error").and_then(Value::as_str)
                && !error.is_empty()
            {
                return Err(ClientError::Rpc(error.to_owned()));
            }
            return Ok(answer);
        }
        Err(ClientError::Auth)
    }

    async fn action(&self, action: &str, hash: &str) -> ClientResult<()> {
        self.request(
            &[
                ("action", action.to_owned()),
                ("hash", hash.to_ascii_uppercase()),
            ],
            None,
        )
        .await?;
        Ok(())
    }
}

/// A row of `list=1` (an array of mixed values).
#[derive(Debug, Default, Clone, PartialEq)]
struct Row {
    hash: String,
    status: i64,
    name: String,
    size: i64,
    /// Per mille.
    progress: i64,
    download_speed: i64,
    eta: i64,
    label: String,
    /// Per mille, -1 when infinite.
    ratio: i64,
    upload_speed: i64,
    /// Without the seeds.
    peers_connected: i64,
    peers_in_swarm: i64,
    seeds_connected: i64,
    seeds_in_swarm: i64,
    remaining: i64,
    message: String,
    save_path: String,
}

fn parse_row(row: &[Value]) -> Option<Row> {
    if row.len() < 19 {
        return None;
    }
    let text = |i: usize| {
        row.get(i)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let number = |i: usize| row.get(i).and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let hash = text(0).to_ascii_lowercase();
    (!hash.is_empty()).then(|| Row {
        hash,
        status: number(1),
        name: text(2),
        size: number(3),
        progress: number(4),
        download_speed: number(9),
        eta: number(10),
        label: text(11),
        ratio: number(7),
        upload_speed: number(8),
        peers_connected: number(12),
        peers_in_swarm: number(13),
        seeds_connected: number(14),
        seeds_in_swarm: number(15),
        remaining: number(18),
        message: text(21),
        save_path: text(26),
    })
}

// µTorrent status flags.
const STARTED: i64 = 1;
const CHECKING: i64 = 2;
const ERROR: i64 = 16;
const PAUSED: i64 = 32;
const QUEUED: i64 = 64;

fn map_state(row: &Row) -> TransferState {
    let has = |flag: i64| row.status & flag != 0;
    if has(ERROR) {
        TransferState::Error
    } else if row.size == 0 {
        TransferState::Metadata
    } else if has(CHECKING) {
        TransferState::Checking
    } else if row.progress >= 1000 && row.remaining == 0 {
        TransferState::Completed
    } else if has(PAUSED) {
        TransferState::Paused
    } else if has(STARTED) && row.download_speed == 0 && row.seeds_connected == 0 {
        TransferState::Stalled
    } else if has(STARTED) {
        TransferState::Downloading
    } else if has(QUEUED) {
        TransferState::Queued
    } else {
        // Stopped.
        TransferState::Paused
    }
}

fn status_of(row: Row) -> TorrentStatus {
    let state = map_state(&row);
    let content_path = (!row.save_path.is_empty()).then(|| {
        if base_name(&row.save_path) == row.name {
            row.save_path.clone()
        } else {
            join_remote(&row.save_path, &row.name)
        }
    });
    TorrentStatus {
        hash: row.hash,
        state,
        raw_state: if row.message.is_empty() {
            row.status.to_string()
        } else {
            row.message
        },
        name: row.name,
        progress: (row.progress as f64 / 1000.0).clamp(0.0, 1.0),
        download_speed: row.download_speed.max(0),
        eta_seconds: (row.eta > 0).then_some(row.eta),
        size: row.size,
        save_path: row.save_path,
        content_path,
        category: row.label,
        ratio: known_ratio(Some(row.ratio as f64 / 1000.0)),
        upload_speed: known(Some(row.upload_speed)),
        seeds: known(Some(row.seeds_connected)),
        peers: known(Some(row.peers_connected)),
        swarm_seeds: known(Some(row.seeds_in_swarm)),
        swarm_peers: known(Some(row.peers_in_swarm)),
        stopped: state == TransferState::Paused,
    }
}

#[async_trait]
impl TorrentClient for UTorrent {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stop_after_metadata: false,
            add_stopped: false,
        }
    }

    async fn test(&self) -> ClientResult<ClientInfo> {
        lock(&self.state).token = None;
        let answer = self
            .request(&[("action", "getsettings".to_owned())], None)
            .await?;
        let build = answer.get("build").and_then(Value::as_i64).unwrap_or(0);
        Ok(ClientInfo {
            name: "µTorrent".into(),
            version: format!("build {build}"),
            api_version: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn ensure_category(&self, _category: &str) -> ClientResult<()> {
        // Labels are free text, set after the torrent is added.
        Ok(())
    }

    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()> {
        match &source {
            TorrentSource::File { name, bytes } => {
                self.request(
                    &[("action", "add-file".to_owned()), ("path", String::new())],
                    Some((name.as_str(), bytes.as_slice())),
                )
                .await?;
            }
            TorrentSource::Magnet(link) => {
                self.request(
                    &[("action", "add-url".to_owned()), ("s", link.clone())],
                    None,
                )
                .await?;
            }
        }
        let Some(hash) = options.info_hash.as_deref() else {
            return Ok(());
        };
        // µTorrent starts what it receives: stop it at once.
        if options.stopped && !options.stop_after_metadata {
            self.action("stop", hash).await?;
        }
        if !options.category.is_empty()
            && let Err(error) = self
                .request(
                    &[
                        ("action", "setprops".to_owned()),
                        ("hash", hash.to_ascii_uppercase()),
                        ("s", "label".to_owned()),
                        ("v", options.category.clone()),
                    ],
                    None,
                )
                .await
        {
            tracing::warn!(%error, "cannot set the µTorrent label");
        }
        Ok(())
    }

    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>> {
        let answer = self
            .request(
                &[
                    ("action", "getfiles".to_owned()),
                    ("hash", hash.to_ascii_uppercase()),
                ],
                None,
            )
            .await?;
        // "files": ["HASH", [[name, size, downloaded, priority, …], …]]
        let rows = answer
            .get("files")
            .and_then(|files| files.get(1))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let row = row.as_array()?;
                let name = row.first()?.as_str()?.replace('\\', "/");
                let size = row.get(1).and_then(Value::as_f64).unwrap_or(0.0) as i64;
                let downloaded = row.get(2).and_then(Value::as_f64).unwrap_or(0.0) as i64;
                let priority = row.get(3).and_then(Value::as_i64).unwrap_or(2);
                Some(TorrentFile {
                    index,
                    name,
                    size,
                    progress: if size > 0 {
                        (downloaded as f64 / size as f64).clamp(0.0, 1.0)
                    } else {
                        1.0
                    },
                    priority,
                })
            })
            .collect())
    }

    /// µTorrent does not tell the state of its trackers.
    async fn trackers(&self, hash: &str) -> ClientResult<Vec<Tracker>> {
        let answer = self
            .request(
                &[
                    ("action", "getprops".to_owned()),
                    ("hash", hash.to_ascii_uppercase()),
                ],
                None,
            )
            .await?;
        // one address per line, the groups separated by an empty line
        let list = answer
            .pointer("/props/0/trackers")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(list.split_whitespace().map(Tracker::new).collect())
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
        // 0: do not download, 2: normal.
        let value = if priority == 0 { 0 } else { 2 };
        let mut params = vec![
            ("action", "setprio".to_owned()),
            ("hash", hash.to_ascii_uppercase()),
            ("p", value.to_string()),
        ];
        params.extend(indexes.iter().map(|index| ("f", index.to_string())));
        self.request(&params, None).await?;
        Ok(())
    }

    async fn start(&self, hash: &str) -> ClientResult<()> {
        self.action("start", hash).await
    }

    async fn stop(&self, hash: &str) -> ClientResult<()> {
        self.action("stop", hash).await
    }

    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        #[derive(Deserialize)]
        struct List {
            #[serde(default)]
            torrents: Vec<Vec<Value>>,
        }
        let answer = self.request(&[("list", "1".to_owned())], None).await?;
        let list: List =
            serde_json::from_value(answer).map_err(|e| ClientError::Parse(e.to_string()))?;
        let wanted: Vec<String> = hashes.iter().map(|h| h.to_ascii_lowercase()).collect();
        Ok(list
            .torrents
            .iter()
            .filter_map(|row| parse_row(row.as_slice()))
            .filter(|row| wanted.contains(&row.hash))
            .map(status_of)
            .collect())
    }

    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()> {
        let action = if delete_files { "removedata" } else { "remove" };
        self.action(action, hash).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientKind;
    use crate::test_server::{Request, Response, Server};
    use serde_json::json;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn config(url: &str) -> ClientConfig {
        ClientConfig {
            kind: ClientKind::UTorrent,
            url: url.to_owned(),
            username: Some("admin".into()),
            password: Some("pass".into()),
            category: "gamedweller".into(),
            save_path: None,
        }
    }

    fn query(request: &Request) -> Vec<(String, String)> {
        Url::parse(&format!("http://x{}", request.path))
            .unwrap()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    fn handler(request: &Request) -> Response {
        if request.header("authorization") != Some("Basic YWRtaW46cGFzcw==") {
            return Response::status(401);
        }
        if request.path.starts_with("/gui/token.html") {
            return Response::text(
                200,
                "<html><div id='token' style='display:none;'>tok-1</div></html>",
            )
            .with_header("Set-Cookie", "GUID=abc; path=/");
        }
        let params = query(request);
        let value = |name: &str| {
            params
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        if value("token") != Some("tok-1") || request.header("cookie") != Some("GUID=abc") {
            return Response::status(400);
        }
        let row = json!([
            HASH.to_uppercase(),
            137,
            "Game",
            1000,
            600,
            600,
            0,
            0,
            0,
            4096,
            30,
            "gamedweller",
            3,
            10,
            2,
            8,
            65536,
            1,
            400,
            "",
            "",
            "Downloading 60.0 %",
            "",
            0,
            0,
            "",
            "D:\\Downloads"
        ]);
        match value("action").or(value("list").map(|_| "list")) {
            Some("getsettings") => Response::json(json!({ "build": 46504, "settings": [] })),
            Some("getfiles") => Response::json(json!({ "files": [HASH.to_uppercase(), [
                ["setup.exe", 900, 450, 2], ["readme.txt.lnk", 100, 0, 2]
            ]]})),
            Some("list") => Response::json(json!({ "build": 46504, "torrents": [row] })),
            Some(_) => Response::json(json!({ "build": 46504 })),
            None => Response::status(400),
        }
    }

    #[tokio::test]
    async fn token_add_stop_label_and_priorities() {
        let server = Server::start(handler).await;
        let client = UTorrent::new(config(&server.url)).unwrap();
        assert_eq!(client.test().await.unwrap().version, "build 46504");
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
        assert!((files[0].progress - 0.5).abs() < 1e-9);
        client.set_file_priority(HASH, &[1], 0).await.unwrap();
        client.start(HASH).await.unwrap();
        let statuses = client.statuses(&[HASH.into()]).await.unwrap();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].hash, HASH);
        assert_eq!(statuses[0].state, TransferState::Downloading);
        assert_eq!(
            statuses[0].content_path.as_deref(),
            Some("D:\\Downloads\\Game")
        );
        assert_eq!(statuses[0].category, "gamedweller");

        let actions: Vec<Vec<(String, String)>> = server
            .requests()
            .iter()
            .filter(|r| !r.path.contains("token.html"))
            .map(query)
            .collect();
        let find = |action: &str| {
            actions
                .iter()
                .find(|q| q.iter().any(|(k, v)| k == "action" && v == action))
                .cloned()
                .unwrap()
        };
        let upload = server
            .requests()
            .into_iter()
            .find(|r| r.method == "POST")
            .unwrap();
        assert!(upload.text().contains("name=\"torrent_file\""));
        assert!(find("stop").contains(&("hash".into(), HASH.to_uppercase())));
        let label = find("setprops");
        assert!(label.contains(&("s".into(), "label".into())));
        assert!(label.contains(&("v".into(), "gamedweller".into())));
        let priority = find("setprio");
        assert!(priority.contains(&("p".into(), "0".into())));
        assert!(priority.contains(&("f".into(), "1".into())));
    }

    #[tokio::test]
    async fn refused_credentials() {
        let server = Server::start(handler).await;
        let client = UTorrent::new(ClientConfig {
            password: Some("wrong".into()),
            ..config(&server.url)
        })
        .unwrap();
        assert_eq!(client.test().await.map(|_| ()), Err(ClientError::Auth));
    }

    #[test]
    fn token_rows_and_states() {
        assert_eq!(
            parse_token("<div id=\"token\" style=\"display:none;\"> abc </div>").as_deref(),
            Some("abc")
        );
        assert_eq!(parse_token("<html></html>"), None);
        assert_eq!(
            gui_url("http://127.0.0.1:8080/gui").unwrap().as_str(),
            "http://127.0.0.1:8080/gui/"
        );
        let row = |status: i64, size: i64, progress: i64, remaining: i64, speed: i64| Row {
            status,
            size,
            progress,
            remaining,
            download_speed: speed,
            ..Row::default()
        };
        assert_eq!(map_state(&row(137, 0, 0, 0, 0)), TransferState::Metadata);
        assert_eq!(map_state(&row(137, 10, 500, 5, 0)), TransferState::Stalled);
        assert_eq!(
            map_state(&row(137, 10, 500, 5, 9)),
            TransferState::Downloading
        );
        assert_eq!(map_state(&row(136, 10, 500, 5, 0)), TransferState::Paused);
        assert_eq!(map_state(&row(169, 10, 500, 5, 0)), TransferState::Paused);
        assert_eq!(
            map_state(&row(136, 10, 1000, 0, 0)),
            TransferState::Completed
        );
        assert_eq!(map_state(&row(152, 10, 500, 5, 0)), TransferState::Error);
        assert_eq!(map_state(&row(130, 10, 500, 5, 0)), TransferState::Checking);
        assert_eq!(map_state(&row(200, 10, 500, 5, 0)), TransferState::Queued);
    }
}
