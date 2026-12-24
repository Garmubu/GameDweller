//! The integrated client: the queue, the sharing limits and the [`TorrentClient`] the rest
//! of GameDweller talks to. The application calls [`Builtin::tick`] about once a second.

use std::collections::{HashMap, HashSet};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gd_clients::{
    AddOptions, Capabilities, ClientError, ClientInfo, ClientResult, SeedRequest, TorrentClient,
    TorrentFile, TorrentSource, TorrentStatus, Tracker, TrackerState, TransferState, redact_links,
};
use gd_core::Database;
use gd_core::builtin_torrents::{self, BuiltinTorrent, NewTorrent};
use gd_core::folders::check_download_folder;
use gd_core::time::now_ms;
use librqbit_tracker_comms::TrackerReport;
use serde::Serialize;
use tokio::sync::Mutex;
use url::Url;

use crate::engine::{AddRequest, Engine, EngineConfig, EngineState, EngineStatus, delete_data};
use crate::error::{TorrentError, TorrentResult};
use crate::metainfo::{Metainfo, numbered};

/// Time allowed to receive the file list of a magnet link.
const METADATA_TIMEOUT: Duration = Duration::from_secs(180);
/// Interval between two looks at the check of files to share.
const CHECK_POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone)]
pub struct BuiltinConfig {
    pub engine: EngineConfig,
    /// Download folder of the new torrents.
    pub folder: Option<PathBuf>,
    /// Sharing stops at this ratio.
    pub ratio_limit: Option<f64>,
    /// Sharing stops after this time.
    pub seed_limit: Option<Duration>,
    /// A download receiving nothing for this long is shown as stalled…
    pub stalled_after: Duration,
    /// …and leaves its place to the next one after this long.
    pub requeue_after: Duration,
    /// Peers known in advance (tests).
    pub peers: Vec<SocketAddr>,
}

impl BuiltinConfig {
    pub fn new(engine: EngineConfig) -> Self {
        Self {
            engine,
            folder: None,
            ratio_limit: Some(1.0),
            seed_limit: None,
            stalled_after: Duration::from_secs(60),
            requeue_after: Duration::from_secs(600),
            peers: Vec::new(),
        }
    }
}

/// What a torrent of the integrated client is doing, as shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinState {
    /// Waiting for its turn.
    Waiting,
    Paused,
    Metadata,
    Checking,
    Downloading,
    /// Nothing received for a while.
    Stalled,
    Seeding,
    /// Downloaded and no longer shared.
    Completed,
    Error,
}

/// A torrent, for the Downloads page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinView {
    pub info_hash: String,
    pub state: BuiltinState,
    /// Place in the queue of the downloads that are not finished, from 1.
    pub rank: Option<usize>,
    pub size: i64,
    pub done: i64,
    /// Bytes per second.
    pub download_speed: u64,
    pub upload_speed: u64,
    pub eta_seconds: Option<i64>,
    pub uploaded: i64,
    pub ratio: f64,
    /// Connected peers that have the whole torrent, and the others; `None` when it does
    /// not run.
    pub seeds: Option<u32>,
    pub peers: Option<u32>,
    /// The same ones, as announced by the trackers.
    pub swarm_seeds: Option<u64>,
    pub swarm_peers: Option<u64>,
    /// Last error of a tracker, without its address.
    pub tracker_error: Option<String>,
    pub private: bool,
    pub folder: String,
    pub added_at: i64,
    pub finished_at: Option<i64>,
    pub error: Option<String>,
}

/// What is only known while the torrent runs.
struct Live {
    received: u64,
    uploaded: u64,
    progressed: Instant,
    measured: Instant,
    seeding_rest: Duration,
    status: Option<EngineStatus>,
    resolving: bool,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            received: 0,
            uploaded: 0,
            progressed: Instant::now(),
            measured: Instant::now(),
            seeding_rest: Duration::ZERO,
            status: None,
            resolving: false,
        }
    }
}

pub struct Builtin {
    db: Database,
    engine: Engine,
    config: BuiltinConfig,
    /// Also serialises every change to the queue.
    live: Mutex<HashMap<String, Live>>,
    /// Nothing is added to a session that is closing.
    closed: AtomicBool,
}

/// The address of a SOCKS5 proxy given as `host:port`, with its account. Names are
/// resolved by the proxy (`socks5h`).
pub fn proxy_url(address: &str, username: &str, password: &str) -> TorrentResult<String> {
    let address = address.trim();
    let mut url = Url::parse(&format!("socks5h://{address}")).map_err(|_| TorrentError::Proxy)?;
    let plain = url.host_str().is_some_and(|host| !host.is_empty())
        && url.port().is_some_and(|port| port > 0)
        && url.username().is_empty()
        && matches!(url.path(), "" | "/");
    if !plain {
        return Err(TorrentError::Proxy);
    }
    if !username.is_empty() {
        url.set_username(username)
            .and_then(|()| url.set_password((!password.is_empty()).then_some(password)))
            .map_err(|()| TorrentError::Proxy)?;
    }
    Ok(url.to_string())
}

/// Checks that the proxy answers.
pub async fn check_proxy(address: &str) -> TorrentResult<()> {
    proxy_url(address, "", "")?;
    let unreachable = || TorrentError::ProxyUnreachable(address.trim().to_owned());
    tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::TcpStream::connect(address.trim()),
    )
    .await
    .map_err(|_| unreachable())?
    .map_err(|_| unreachable())?;
    Ok(())
}

/// Checks that a download folder can be written and, with `port`, that it is free.
pub fn check_settings(folder: Option<&Path>, port: Option<u16>) -> TorrentResult<()> {
    let folder = folder.ok_or(TorrentError::NoFolder)?;
    let refused = || TorrentError::Folder(folder.display().to_string());
    check_download_folder(&folder.display().to_string()).map_err(|_| refused())?;
    let probe = folder.join(".gamedweller-write-test");
    std::fs::create_dir_all(folder).map_err(|_| refused())?;
    std::fs::write(&probe, b"").map_err(|_| refused())?;
    std::fs::remove_file(&probe).ok();
    if let Some(port) = port {
        TcpListener::bind(("0.0.0.0", port)).map_err(|_| TorrentError::PortBusy(port))?;
    }
    Ok(())
}

impl Builtin {
    pub async fn start(db: Database, config: BuiltinConfig) -> TorrentResult<Self> {
        let engine = Engine::start(config.engine.clone()).await?;
        std::fs::create_dir_all(config.engine.data_dir.join("torrents"))
            .map_err(|e| TorrentError::Start(e.to_string()))?;
        Ok(Self {
            db,
            engine,
            config,
            live: Mutex::default(),
            closed: AtomicBool::new(false),
        })
    }

    /// Port of incoming connections; none through a proxy.
    pub fn port(&self) -> Option<u16> {
        self.engine.port()
    }

    pub fn config(&self) -> &BuiltinConfig {
        &self.config
    }

    /// Closes the session; the torrents resume where they are at the next start.
    pub async fn stop(&self) {
        let _queue = self.live.lock().await;
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.engine.stop().await;
        }
    }

    /// Makes the engine follow the queue and records the progress.
    pub async fn tick(self: &Arc<Self>) -> TorrentResult<()> {
        let mut live = self.live.lock().await;
        if self.closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        let mut torrents = builtin_torrents::list(&self.db).await?;
        self.measure(&mut live, &mut torrents).await?;
        self.resolve_magnets(&mut live, &torrents);
        self.apply_queue(&mut live, &mut torrents).await
    }

    fn resolve_magnets(
        self: &Arc<Self>,
        live: &mut HashMap<String, Live>,
        torrents: &[BuiltinTorrent],
    ) {
        for torrent in torrents {
            let Some(magnet) = torrent.magnet.clone().filter(|_| torrent.error.is_none()) else {
                continue;
            };
            let entry = live.entry(torrent.info_hash.clone()).or_default();
            if std::mem::replace(&mut entry.resolving, true) {
                continue;
            }
            let client = self.clone();
            let hash = torrent.info_hash.clone();
            tokio::spawn(async move {
                let found = client
                    .engine
                    .resolve_magnet(&magnet, client.config.peers.clone(), METADATA_TIMEOUT)
                    .await;
                if let Err(error) = client.resolved(&hash, found).await {
                    tracing::warn!("the file list of a magnet link could not be kept: {error}");
                }
            });
        }
    }

    async fn resolved(&self, hash: &str, found: TorrentResult<Vec<u8>>) -> TorrentResult<()> {
        let mut live = self.live.lock().await;
        live.entry(hash.to_owned()).or_default().resolving = false;
        // removed while its file list was awaited
        let Some(mut torrent) = builtin_torrents::find(&self.db, hash).await? else {
            return Ok(());
        };
        let meta = found.and_then(|bytes| {
            let meta = Metainfo::parse(&bytes)?;
            if meta.info_hash != hash {
                return Err(TorrentError::InvalidMagnet);
            }
            Ok((meta, bytes))
        });
        match meta {
            Ok((meta, bytes)) => {
                let root = self.free_root(&meta, Path::new(&torrent.folder)).await?;
                self.write_torrent(hash, &bytes)?;
                torrent.name = root.clone();
                torrent.root = Some(root);
                torrent.private = meta.private;
                torrent.size = to_i64(meta.wanted_size(&torrent.excluded));
                torrent.magnet = None;
            }
            Err(error) => torrent.error = Some(error.to_string()),
        }
        builtin_torrents::save(&self.db, &torrent).await?;
        Ok(())
    }

    /// Reads the engine: progress, amounts, end of download and end of sharing.
    async fn measure(
        &self,
        live: &mut HashMap<String, Live>,
        torrents: &mut [BuiltinTorrent],
    ) -> TorrentResult<()> {
        let waiting = torrents.iter().filter(|t| is_queued(t)).count() > 1;
        let last = torrents.iter().map(|t| t.position).max().unwrap_or(0);
        for torrent in torrents {
            let before = torrent.clone();
            let entry = live.entry(torrent.info_hash.clone()).or_default();
            entry.status = self.engine.status(&torrent.info_hash);
            let elapsed = entry.measured.elapsed();
            entry.measured = Instant::now();
            let Some(status) = entry.status.clone() else {
                entry.progressed = Instant::now();
                continue;
            };
            // the counters of the engine start again with each start of the torrent
            let since = |now: u64, last: u64| now.checked_sub(last).unwrap_or(now);
            let received = since(status.received, entry.received);
            let uploaded = since(status.uploaded, entry.uploaded);
            entry.received = status.received;
            entry.uploaded = status.uploaded;
            torrent.received = torrent.received.saturating_add(to_i64(received));
            torrent.uploaded = torrent.uploaded.saturating_add(to_i64(uploaded));
            if received > 0 || status.state != EngineState::Downloading {
                entry.progressed = Instant::now();
            }
            match status.state {
                EngineState::Checking => {}
                EngineState::Error => {
                    torrent.error = Some(status.error.unwrap_or_else(|| "unknown error".into()));
                    self.engine.forget(&torrent.info_hash).await?;
                }
                _ => {
                    torrent.done = to_i64(status.done);
                    if status.finished && torrent.finished_at.is_none() {
                        torrent.finished_at = Some(now_ms());
                        self.engine.remember(&torrent.info_hash);
                    } else if !status.finished
                        && !torrent.seed_only
                        && torrent.finished_at.is_some()
                    {
                        // files changed since the download: it goes back to the queue
                        torrent.finished_at = None;
                    }
                }
            }
            if status.state == EngineState::Seeding {
                entry.seeding_rest += elapsed;
                let seconds = entry.seeding_rest.as_secs();
                entry.seeding_rest -= Duration::from_secs(seconds);
                torrent.seed_seconds = torrent.seed_seconds.saturating_add(to_i64(seconds));
            }
            if torrent.finished_at.is_some() && !torrent.unlimited && self.limit_reached(torrent) {
                torrent.sharing = false;
            }
            if status.state == EngineState::Downloading
                && waiting
                && entry.progressed.elapsed() >= self.config.requeue_after
            {
                torrent.position = last + 1;
                entry.progressed = Instant::now();
            }
            if *torrent != before {
                builtin_torrents::save(&self.db, torrent).await?;
            }
        }
        Ok(())
    }

    fn limit_reached(&self, torrent: &BuiltinTorrent) -> bool {
        let ratio = self
            .config
            .ratio_limit
            .is_some_and(|limit| ratio(torrent) >= limit);
        let time = self.config.seed_limit.is_some_and(|limit| {
            u64::try_from(torrent.seed_seconds).unwrap_or(0) >= limit.as_secs()
        });
        ratio || time
    }

    /// One download at a time, the first of the queue; the finished ones are shared.
    async fn apply_queue(
        &self,
        live: &mut HashMap<String, Live>,
        torrents: &mut [BuiltinTorrent],
    ) -> TorrentResult<()> {
        torrents.sort_by_key(|torrent| (torrent.position, torrent.added_at));
        let slot = torrents
            .iter()
            .find(|t| is_queued(t) && t.magnet.is_none())
            .map(|t| t.info_hash.clone());
        // first what stops, so that two downloads never run together
        for torrent in torrents.iter() {
            let runs = slot.as_ref() == Some(&torrent.info_hash) || is_shared(torrent);
            if !runs {
                self.engine.pause(&torrent.info_hash).await?;
            }
        }
        for torrent in torrents.iter_mut() {
            let shared = is_shared(torrent);
            if slot.as_ref() != Some(&torrent.info_hash) && !shared {
                continue;
            }
            if self.engine.contains(&torrent.info_hash) {
                // files only shared are checked before anything is offered
                let checked = torrent
                    .seed_only
                    .then(|| self.engine.checked(&torrent.info_hash));
                match checked {
                    Some(None) => {}
                    Some(Some(false)) => {
                        tracing::warn!("files of a cross-seed changed: it is removed");
                        self.drop_torrent(live, torrent, false).await?;
                    }
                    _ => self.engine.resume(&torrent.info_hash).await?,
                }
                continue;
            }
            let meta = match self.metainfo(torrent) {
                Ok(meta) => meta,
                Err(error) => {
                    torrent.error = Some(error.to_string());
                    builtin_torrents::save(&self.db, torrent).await?;
                    continue;
                }
            };
            // Files deleted outside GameDweller are not downloaded again to be shared.
            if shared && !files_there(&meta, Path::new(&torrent.folder), &torrent.excluded) {
                torrent.sharing = false;
                builtin_torrents::save(&self.db, torrent).await?;
                continue;
            }
            let entry = live.entry(torrent.info_hash.clone()).or_default();
            *entry = Live::default();
            let request = AddRequest {
                torrent: meta,
                folder: PathBuf::from(&torrent.folder),
                excluded: torrent.excluded.iter().copied().collect(),
                paused: torrent.seed_only,
                read_only: torrent.seed_only,
                peers: self.config.peers.clone(),
            };
            if let Err(error) = self.engine.add(request).await {
                torrent.error = Some(error.to_string());
                builtin_torrents::save(&self.db, torrent).await?;
            }
        }
        Ok(())
    }

    fn torrent_path(&self, hash: &str) -> PathBuf {
        self.config
            .engine
            .data_dir
            .join("torrents")
            .join(format!("{hash}.torrent"))
    }

    fn write_torrent(&self, hash: &str, bytes: &[u8]) -> TorrentResult<()> {
        std::fs::write(self.torrent_path(hash), bytes)
            .map_err(|e| TorrentError::Engine(e.to_string()))
    }

    /// The `.torrent` of a torrent, with its files under the name they have on the disk.
    fn metainfo(&self, torrent: &BuiltinTorrent) -> TorrentResult<Metainfo> {
        let bytes = std::fs::read(self.torrent_path(&torrent.info_hash))
            .map_err(|e| TorrentError::InvalidTorrent(e.to_string()))?;
        let mut meta = Metainfo::parse(&bytes)?;
        if let Some(root) = &torrent.root {
            meta.set_root(root);
        }
        Ok(meta)
    }

    /// A name for the files that nothing in the download folder has.
    async fn free_root(&self, meta: &Metainfo, folder: &Path) -> TorrentResult<String> {
        let taken: HashSet<String> = builtin_torrents::list(&self.db)
            .await?
            .into_iter()
            .filter(|torrent| Path::new(&torrent.folder) == folder)
            .filter_map(|torrent| torrent.root)
            .map(|root| root.to_lowercase())
            .collect();
        Ok(numbered(&meta.name, |name| {
            !taken.contains(&name.to_lowercase()) && !folder.join(name).exists()
        }))
    }

    async fn add_torrent(&self, source: TorrentSource, options: &AddOptions) -> TorrentResult<()> {
        let folder = self.config.folder.clone().ok_or(TorrentError::NoFolder)?;
        check_settings(Some(&folder), None)?;
        let _queue = self.live.lock().await;
        let paused = options.stopped || options.stop_after_metadata;
        let mut new = NewTorrent {
            folder: folder.display().to_string(),
            paused,
            ..NewTorrent::default()
        };
        match source {
            TorrentSource::File { bytes, .. } => {
                let mut meta = Metainfo::parse(&bytes)?;
                if builtin_torrents::find(&self.db, &meta.info_hash)
                    .await?
                    .is_some()
                {
                    return Ok(());
                }
                let root = self.free_root(&meta, &folder).await?;
                meta.set_root(&root);
                self.write_torrent(&meta.info_hash, &bytes)?;
                new.info_hash = meta.info_hash.clone();
                new.name = root.clone();
                new.root = Some(root);
                new.private = meta.private;
                new.size = to_i64(meta.wanted_size(&[]));
            }
            TorrentSource::Magnet(magnet) => {
                let hash = options
                    .info_hash
                    .clone()
                    .ok_or(TorrentError::InvalidMagnet)?
                    .to_lowercase();
                if builtin_torrents::find(&self.db, &hash).await?.is_some() {
                    return Ok(());
                }
                new.name = Url::parse(&magnet)
                    .ok()
                    .and_then(|url| {
                        url.query_pairs()
                            .find(|(key, _)| key == "dn")
                            .map(|(_, name)| name.into_owned())
                    })
                    .unwrap_or_else(|| hash.clone());
                new.info_hash = hash;
                new.magnet = Some(magnet);
            }
        }
        builtin_torrents::insert(&self.db, &new).await?;
        Ok(())
    }

    /// Changes a torrent of the queue; the engine follows at the next tick.
    async fn change(
        &self,
        hash: &str,
        change: impl FnOnce(&mut BuiltinTorrent, &[BuiltinTorrent]),
    ) -> TorrentResult<()> {
        let _queue = self.live.lock().await;
        let torrents = builtin_torrents::list(&self.db).await?;
        if let Some(mut torrent) = torrents.iter().find(|t| t.info_hash == hash).cloned() {
            change(&mut torrent, &torrents);
            builtin_torrents::save(&self.db, &torrent).await?;
        }
        Ok(())
    }

    pub async fn pause(&self, hash: &str) -> TorrentResult<()> {
        self.change(hash, |torrent, _| torrent.paused = true).await
    }

    /// Takes a torrent out of pause, or tries again after an error.
    pub async fn resume(&self, hash: &str) -> TorrentResult<()> {
        self.change(hash, |torrent, _| {
            torrent.paused = false;
            torrent.error = None;
        })
        .await
    }

    /// Puts a download at the head of the queue.
    pub async fn download_now(&self, hash: &str) -> TorrentResult<()> {
        self.change(hash, |torrent, torrents| {
            torrent.position = torrents.iter().map(|t| t.position).min().unwrap_or(0) - 1;
            torrent.paused = false;
            torrent.error = None;
        })
        .await
    }

    /// Stops or restarts the sharing of a finished torrent. Restarted by hand, it is no
    /// longer limited by the ratio or the time.
    pub async fn set_sharing(&self, hash: &str, sharing: bool) -> TorrentResult<()> {
        self.change(hash, |torrent, _| {
            torrent.sharing = sharing;
            if sharing {
                torrent.unlimited = true;
                torrent.paused = false;
                torrent.error = None;
            }
        })
        .await
    }

    pub async fn delete(&self, hash: &str, delete_files: bool) -> TorrentResult<()> {
        let mut live = self.live.lock().await;
        let Some(torrent) = builtin_torrents::find(&self.db, hash).await? else {
            return Ok(());
        };
        self.drop_torrent(&mut live, &torrent, delete_files).await
    }

    async fn drop_torrent(
        &self,
        live: &mut HashMap<String, Live>,
        torrent: &BuiltinTorrent,
        delete_files: bool,
    ) -> TorrentResult<()> {
        let hash = torrent.info_hash.as_str();
        self.engine.forget(hash).await?;
        live.remove(hash);
        // the files of a cross-seed belong to the torrent they come from
        let delete_files = delete_files && !torrent.seed_only;
        // without its .torrent, a torrent has nothing but its row (a magnet)
        if let Ok(meta) = self.metainfo(torrent) {
            delete_data(
                &self.config.engine.data_dir,
                &meta,
                Path::new(&torrent.folder),
                delete_files,
            )
            .map_err(|e| TorrentError::Engine(e.to_string()))?;
        }
        std::fs::remove_file(self.torrent_path(hash)).ok();
        builtin_torrents::delete(&self.db, hash).await?;
        Ok(())
    }

    /// Shares files already there (cross-seed): the torrent is only kept when every piece
    /// is found, and its files are never written. Returns whether it was kept.
    async fn share_existing(&self, request: &SeedRequest) -> ClientResult<bool> {
        let meta = Metainfo::parse(&request.file)?;
        let hash = meta.info_hash.clone();
        let known = builtin_torrents::find(&self.db, &hash)
            .await
            .map_err(TorrentError::from)?;
        if known.is_some() || self.engine.contains(&hash) {
            return Err(ClientError::AlreadyThere);
        }
        let folder = PathBuf::from(&request.save_path);
        let added = AddRequest {
            torrent: meta.clone(),
            folder: folder.clone(),
            excluded: HashSet::new(),
            paused: true,
            read_only: true,
            peers: self.config.peers.clone(),
        };
        self.engine.add(added).await?;
        let complete = loop {
            if self.closed.load(Ordering::SeqCst) {
                return Ok(false);
            }
            match self.engine.checked(&hash) {
                Some(complete) => break complete,
                None => tokio::time::sleep(CHECK_POLL).await,
            }
        };
        let _queue = self.live.lock().await;
        if !complete {
            self.engine.forget(&hash).await?;
            delete_data(&self.config.engine.data_dir, &meta, &folder, false)
                .map_err(|e| TorrentError::Engine(e.to_string()))?;
            return Ok(false);
        }
        self.write_torrent(&hash, &request.file)?;
        let new = NewTorrent {
            info_hash: hash,
            name: meta.name.clone(),
            folder: request.save_path.clone(),
            root: Some(meta.name.clone()),
            private: meta.private,
            size: to_i64(meta.wanted_size(&[])),
            seed_only: true,
            ..NewTorrent::default()
        };
        builtin_torrents::insert(&self.db, &new)
            .await
            .map_err(TorrentError::from)?;
        Ok(true)
    }

    /// Every torrent, in queue order.
    pub async fn views(&self) -> TorrentResult<Vec<BuiltinView>> {
        let live = self.live.lock().await;
        let mut rank = 0;
        Ok(builtin_torrents::list(&self.db)
            .await?
            .into_iter()
            .map(|torrent| {
                let entry = live.get(&torrent.info_hash);
                let place = (torrent.finished_at.is_none() && !torrent.paused).then(|| {
                    rank += 1;
                    rank
                });
                self.view(torrent, entry, place)
            })
            .collect())
    }

    fn view(
        &self,
        torrent: BuiltinTorrent,
        live: Option<&Live>,
        rank: Option<usize>,
    ) -> BuiltinView {
        let status = live.and_then(|live| live.status.as_ref());
        let running = status.filter(|status| status.state != EngineState::Paused);
        let state = if torrent.error.is_some() {
            BuiltinState::Error
        } else if torrent.magnet.is_some() {
            BuiltinState::Metadata
        } else if !torrent.paused
            && running.is_some_and(|status| status.state == EngineState::Checking)
        {
            BuiltinState::Checking
        } else if torrent.finished_at.is_some() {
            if is_shared(&torrent) {
                BuiltinState::Seeding
            } else {
                BuiltinState::Completed
            }
        } else if torrent.paused {
            BuiltinState::Paused
        } else if running.is_none() {
            BuiltinState::Waiting
        } else if live.is_some_and(|live| live.progressed.elapsed() >= self.config.stalled_after) {
            BuiltinState::Stalled
        } else {
            BuiltinState::Downloading
        };
        let download_speed = running.map_or(0, |status| status.download_speed);
        let left = u64::try_from(torrent.size - torrent.done).unwrap_or(0);
        let reports: Vec<TrackerReport> = self
            .engine
            .trackers(&torrent.info_hash)
            .into_iter()
            .map(|(_, report)| report)
            .collect();
        BuiltinView {
            ratio: ratio(&torrent),
            eta_seconds: (state == BuiltinState::Downloading && download_speed > 0)
                .then(|| to_i64(left / download_speed)),
            info_hash: torrent.info_hash,
            state,
            rank,
            size: torrent.size,
            done: torrent.done,
            download_speed,
            upload_speed: running.map_or(0, |status| status.upload_speed),
            uploaded: torrent.uploaded,
            seeds: running.map(|status| status.seeds),
            peers: running.map(|status| status.peers),
            // the largest count: the trackers announce the same peers
            swarm_seeds: reports.iter().filter_map(|report| report.seeders).max(),
            swarm_peers: reports.iter().filter_map(|report| report.leechers).max(),
            tracker_error: reports
                .iter()
                .find_map(|report| report.error.as_deref())
                .map(redact_links),
            private: torrent.private,
            folder: torrent.folder,
            added_at: torrent.added_at,
            finished_at: torrent.finished_at,
            error: torrent.error,
        }
    }
}

/// A download waiting for its turn or having it.
fn is_queued(torrent: &BuiltinTorrent) -> bool {
    torrent.finished_at.is_none() && !torrent.paused && torrent.error.is_none()
}

/// A finished torrent being shared.
fn is_shared(torrent: &BuiltinTorrent) -> bool {
    torrent.finished_at.is_some() && torrent.sharing && !torrent.paused && torrent.error.is_none()
}

fn ratio(torrent: &BuiltinTorrent) -> f64 {
    if torrent.size <= 0 {
        return 0.0;
    }
    torrent.uploaded as f64 / torrent.size as f64
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// The trackers named by a magnet link.
fn magnet_trackers(magnet: &str) -> Vec<String> {
    let Ok(url) = Url::parse(magnet) else {
        return Vec::new();
    };
    url.query_pairs()
        .filter(|(key, _)| key == "tr")
        .map(|(_, tracker)| tracker.into_owned())
        .collect()
}

/// Whether every wanted file is there with its size.
fn files_there(meta: &Metainfo, folder: &Path, excluded: &[usize]) -> bool {
    meta.files
        .iter()
        .enumerate()
        .filter(|(index, file)| !file.padding && !excluded.contains(index))
        .all(|(_, file)| {
            let path = file
                .path
                .split('/')
                .fold(folder.to_path_buf(), |path, part| path.join(part));
            std::fs::metadata(path).is_ok_and(|metadata| metadata.len() == file.size)
        })
}

#[async_trait]
impl TorrentClient for Builtin {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            stop_after_metadata: true,
            add_stopped: true,
        }
    }

    async fn test(&self) -> ClientResult<ClientInfo> {
        check_settings(self.config.folder.as_deref(), None)?;
        Ok(ClientInfo {
            name: "GameDweller".into(),
            version: self.config.engine.version.clone(),
            api_version: String::new(),
            warnings: Vec::new(),
        })
    }

    async fn ensure_category(&self, _category: &str) -> ClientResult<()> {
        Ok(())
    }

    fn can_seed(&self) -> bool {
        true
    }

    async fn seed_existing(&self, request: &SeedRequest) -> ClientResult<()> {
        if self.share_existing(request).await? {
            Ok(())
        } else {
            Err(ClientError::Incomplete)
        }
    }

    async fn add(&self, source: TorrentSource, options: &AddOptions) -> ClientResult<()> {
        Ok(self.add_torrent(source, options).await?)
    }

    async fn files(&self, hash: &str) -> ClientResult<Vec<TorrentFile>> {
        let torrent = builtin_torrents::find(&self.db, hash)
            .await
            .map_err(TorrentError::from)?
            .ok_or(ClientError::Missing)?;
        if torrent.magnet.is_some() {
            // the caller waits for the list; a failure has its own message
            return match torrent.error {
                Some(error) => Err(ClientError::Rpc(error)),
                None => Ok(Vec::new()),
            };
        }
        let meta = self.metainfo(&torrent)?;
        Ok(meta
            .files
            .iter()
            .enumerate()
            .filter(|(_, file)| !file.padding)
            .map(|(index, file)| TorrentFile {
                index,
                name: file.path.clone(),
                size: to_i64(file.size),
                progress: 0.0,
                priority: i64::from(!torrent.excluded.contains(&index)),
            })
            .collect())
    }

    async fn trackers(&self, hash: &str) -> ClientResult<Vec<Tracker>> {
        let torrent = builtin_torrents::find(&self.db, hash)
            .await
            .map_err(TorrentError::from)?
            .ok_or(ClientError::Missing)?;
        let addresses = match &torrent.magnet {
            Some(magnet) => magnet_trackers(magnet),
            None => self.metainfo(&torrent)?.trackers,
        };
        let reports: HashMap<Url, TrackerReport> = self.engine.trackers(hash).into_iter().collect();
        Ok(addresses
            .iter()
            .map(|address| {
                let mut tracker = Tracker::new(address);
                // one that is not used (UDP through a proxy) has no report
                let report = Url::parse(address).ok().and_then(|url| reports.get(&url));
                if let Some(report) = report {
                    tracker.state = Some(if report.answered {
                        TrackerState::Working
                    } else {
                        TrackerState::Waiting
                    });
                    tracker.seeds = report.seeders.map(to_i64);
                    tracker.peers = report.leechers.map(to_i64);
                    if let Some(error) = &report.error {
                        tracker.failed(error);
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
        let _queue = self.live.lock().await;
        let mut torrent = builtin_torrents::get(&self.db, hash)
            .await
            .map_err(TorrentError::from)?;
        let mut excluded: HashSet<usize> = torrent.excluded.iter().copied().collect();
        for index in indexes {
            if priority == 0 {
                excluded.insert(*index);
            } else {
                excluded.remove(index);
            }
        }
        let mut excluded: Vec<usize> = excluded.into_iter().collect();
        excluded.sort_unstable();
        if excluded == torrent.excluded {
            return Ok(());
        }
        torrent.size = to_i64(self.metainfo(&torrent)?.wanted_size(&excluded));
        torrent.excluded = excluded;
        // added again with its new list of files at the next tick
        self.engine.forget(hash).await?;
        builtin_torrents::save(&self.db, &torrent)
            .await
            .map_err(TorrentError::from)?;
        Ok(())
    }

    async fn start(&self, hash: &str) -> ClientResult<()> {
        Ok(self.resume(hash).await?)
    }

    async fn stop(&self, hash: &str) -> ClientResult<()> {
        Ok(self.pause(hash).await?)
    }

    async fn statuses(&self, hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        let torrents = builtin_torrents::list(&self.db)
            .await
            .map_err(TorrentError::from)?;
        Ok(self
            .views()
            .await?
            .into_iter()
            .filter(|view| hashes.contains(&view.info_hash))
            .filter_map(|view| {
                let torrent = torrents.iter().find(|t| t.info_hash == view.info_hash)?;
                let state = match view.state {
                    BuiltinState::Waiting => TransferState::Queued,
                    BuiltinState::Paused => TransferState::Paused,
                    BuiltinState::Metadata => TransferState::Metadata,
                    BuiltinState::Checking => TransferState::Checking,
                    BuiltinState::Downloading => TransferState::Downloading,
                    BuiltinState::Stalled => TransferState::Stalled,
                    BuiltinState::Seeding | BuiltinState::Completed => TransferState::Completed,
                    BuiltinState::Error => TransferState::Error,
                };
                Some(TorrentStatus {
                    hash: view.info_hash,
                    name: torrent.name.clone(),
                    state,
                    raw_state: String::new(),
                    progress: if view.finished_at.is_some() {
                        1.0
                    } else if view.size > 0 {
                        view.done as f64 / view.size as f64
                    } else {
                        0.0
                    },
                    download_speed: to_i64(view.download_speed),
                    eta_seconds: view.eta_seconds,
                    size: view.size,
                    save_path: view.folder.clone(),
                    content_path: torrent
                        .root
                        .as_ref()
                        .map(|root| Path::new(&view.folder).join(root).display().to_string()),
                    category: String::new(),
                    ratio: Some(view.ratio),
                    upload_speed: Some(to_i64(view.upload_speed)),
                    seeds: view.seeds.map(i64::from),
                    peers: view.peers.map(i64::from),
                    swarm_seeds: view.swarm_seeds.map(to_i64),
                    swarm_peers: view.swarm_peers.map(to_i64),
                    stopped: matches!(
                        view.state,
                        BuiltinState::Paused | BuiltinState::Completed | BuiltinState::Error
                    ),
                })
            })
            .collect())
    }

    async fn remove(&self, hash: &str, delete_files: bool) -> ClientResult<()> {
        Ok(self.delete(hash, delete_files).await?)
    }
}

#[cfg(test)]
mod tests;
