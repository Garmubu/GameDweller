//! The engine: one `librqbit` session, with our storage, our file names and no memory of its
//! own of the torrents (the application says which ones run).

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gd_common::sync::lock;
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::limits::LimitsConfig;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ConnectionOptions, DhtSessionConfig,
    ListenerMode, ListenerOptions, Magnet, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState,
};
use librqbit_tracker_comms::{TrackerReport, tracker_reports};
use url::Url;

use crate::error::{TorrentError, TorrentResult};
use crate::metainfo::{Metainfo, is_http_tracker};
use crate::storage::{Layout, SafeStorageFactory, Slot};

/// Settings of the engine; changing one restarts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// Data of the engine: pieces already checked, `.parts` files, DHT nodes.
    pub data_dir: PathBuf,
    /// Version announced to trackers and peers, as `GameDweller/x.y.z`.
    pub version: String,
    /// Address and port of incoming connections (`::` for every IPv4 and IPv6 address).
    pub listen_ip: IpAddr,
    pub port: u16,
    pub upnp: bool,
    /// Bytes per second.
    pub download_limit: Option<u32>,
    pub upload_limit: Option<u32>,
    /// `socks5h://[user:password@]host:port`. Every connection goes through it: DHT, local
    /// discovery, incoming connections and UDP trackers, which would show the address of
    /// the user, are turned off.
    pub proxy: Option<String>,
    /// Find peers without a tracker (DHT and local discovery). Never with a proxy.
    pub discovery: bool,
}

/// A torrent to run.
#[derive(Debug, Clone)]
pub struct AddRequest {
    pub torrent: Metainfo,
    /// Download folder of the torrent.
    pub folder: PathBuf,
    /// Indexes of the files left out.
    pub excluded: HashSet<usize>,
    pub paused: bool,
    /// Only shares the files already there (cross-seed): nothing is ever written.
    pub read_only: bool,
    /// Peers known in advance.
    pub peers: Vec<SocketAddr>,
}

/// What a torrent of the engine is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Checking,
    Downloading,
    Seeding,
    Paused,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EngineStatus {
    pub state: EngineState,
    /// Bytes of the wanted files already there, and their total size.
    pub done: u64,
    pub total: u64,
    pub finished: bool,
    /// Bytes received and sent since the torrent was started.
    pub received: u64,
    pub uploaded: u64,
    /// Bytes per second.
    pub download_speed: u64,
    pub upload_speed: u64,
    /// Connected peers: those that have the whole torrent, and the others.
    pub seeds: u32,
    pub peers: u32,
    pub error: Option<String>,
}

pub struct Engine {
    session: Arc<Session>,
    peer_id: Id20,
    config: EngineConfig,
    layouts: Mutex<HashMap<String, Arc<Layout>>>,
}

impl Engine {
    pub async fn start(config: EngineConfig) -> TorrentResult<Self> {
        let failed = |e: anyhow::Error| TorrentError::Start(format!("{e:#}"));
        let session_dir = config.data_dir.join("session");
        std::fs::create_dir_all(&session_dir).map_err(|e| TorrentError::Start(e.to_string()))?;
        // The session would restart what it remembers, outside the queue of the
        // application: only the checked pieces are kept from one start to the next.
        for name in ["session.json", "session.json.tmp"] {
            std::fs::remove_file(session_dir.join(name)).ok();
        }
        let direct = config.proxy.is_none();
        let peer_id = peer_id(&config.version);
        let options = SessionOptions {
            dht: (direct && config.discovery).then(|| DhtSessionConfig {
                bootstrap_addrs: None,
                port: None,
                persistence: Some(DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(config.data_dir.join("dht.json")),
                }),
            }),
            disable_local_service_discovery: !(direct && config.discovery),
            listen: direct.then(|| ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::new(config.listen_ip, config.port),
                enable_upnp_port_forwarding: config.upnp,
                ipv4_only: config.listen_ip.is_ipv4(),
                ..ListenerOptions::default()
            }),
            connect: Some(ConnectionOptions {
                proxy_url: config.proxy.clone(),
                ..ConnectionOptions::default()
            }),
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(session_dir),
            }),
            fastresume: true,
            ratelimits: LimitsConfig {
                upload_bps: config.upload_limit.and_then(NonZeroU32::new),
                download_bps: config.download_limit.and_then(NonZeroU32::new),
            },
            peer_id: Some(peer_id),
            client_name_and_version: Some(format!("GameDweller/{}", config.version)),
            ..SessionOptions::default()
        };
        let session = Session::new_with_opts(config.data_dir.join("downloads"), options)
            .await
            .map_err(failed)?;
        Ok(Self {
            session,
            peer_id,
            config,
            layouts: Mutex::default(),
        })
    }

    /// Port of incoming connections, when the engine listens.
    pub fn port(&self) -> Option<u16> {
        self.session.listen_addr().map(|address| address.port())
    }

    fn handle(&self, info_hash: &str) -> Option<Arc<ManagedTorrent>> {
        self.session.with_torrents(|torrents| {
            torrents
                .map(|(_, torrent)| torrent)
                .find(|torrent| torrent.info_hash().as_string() == info_hash)
                .cloned()
        })
    }

    pub fn contains(&self, info_hash: &str) -> bool {
        self.handle(info_hash).is_some()
    }

    /// Adds a torrent; does nothing when it is already there.
    pub async fn add(&self, request: AddRequest) -> TorrentResult<()> {
        let meta = &request.torrent;
        if self.contains(&meta.info_hash) {
            return Ok(());
        }
        let layout = Arc::new(layout_of(
            &self.config.data_dir,
            meta,
            &request.folder,
            &request.excluded,
            request.read_only,
        ));
        // A SOCKS proxy does not carry UDP trackers. Only the first tracker of a private
        // torrent is used by librqbit: it is chosen here rather than at random.
        let mut bytes = meta.with_trackers(|t| self.config.proxy.is_none() || is_http_tracker(t));
        if meta.private {
            let first = Metainfo::parse(&bytes)?.trackers.into_iter().next();
            bytes = meta.with_trackers(|t| first.as_deref() == Some(t));
        }
        let only_files: Vec<usize> = (0..meta.files.len())
            .filter(|index| !request.excluded.contains(index))
            .collect();
        // `librqbit` trusts the pieces it had checked without comparing their hashes again:
        // they are only kept when the files are as they were left.
        let record = record_path(&self.config.data_dir, &meta.info_hash);
        if std::fs::read_to_string(&record).ok() != Some(fingerprint(&layout)) {
            remove_if_there(&bitfield_path(&self.config.data_dir, &meta.info_hash))
                .map_err(|e| TorrentError::Engine(e.to_string()))?;
        }
        // written again once the torrent is paused, finished or closed
        remove_if_there(&record).map_err(|e| TorrentError::Engine(e.to_string()))?;
        let options = AddTorrentOptions {
            paused: request.paused,
            only_files: Some(only_files),
            overwrite: true,
            output_folder: Some(request.folder.display().to_string()),
            storage_factory: Some(SafeStorageFactory(layout.clone()).boxed()),
            initial_peers: (!request.peers.is_empty()).then_some(request.peers),
            ..AddTorrentOptions::default()
        };
        lock(&self.layouts).insert(meta.info_hash.clone(), layout);
        self.session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(options))
            .await
            .map_err(TorrentError::engine)?;
        Ok(())
    }

    pub async fn pause(&self, info_hash: &str) -> TorrentResult<()> {
        let Some(torrent) = self.handle(info_hash) else {
            return Ok(());
        };
        if torrent.is_paused() {
            return Ok(());
        }
        self.session
            .pause(&torrent)
            .await
            .map_err(TorrentError::engine)?;
        self.remember(info_hash);
        Ok(())
    }

    /// Records the files of a torrent as they are, so that the next start does not check
    /// all of them again. To call once nothing writes them any more (paused or finished).
    pub fn remember(&self, info_hash: &str) {
        let Some(layout) = lock(&self.layouts).get(info_hash).cloned() else {
            return;
        };
        let record = record_path(&self.config.data_dir, info_hash);
        if let Err(error) = std::fs::write(record, fingerprint(&layout)) {
            tracing::warn!("the state of a torrent could not be recorded: {error}");
        }
    }

    pub async fn resume(&self, info_hash: &str) -> TorrentResult<()> {
        let Some(torrent) = self.handle(info_hash) else {
            return Ok(());
        };
        if !torrent.is_paused() {
            return Ok(());
        }
        let record = record_path(&self.config.data_dir, info_hash);
        remove_if_there(&record).map_err(|e| TorrentError::Engine(e.to_string()))?;
        self.session
            .unpause(&torrent)
            .await
            .map_err(TorrentError::engine)
    }

    /// Takes a torrent out of the engine; its files stay (see [`delete_data`]).
    ///
    /// [`delete_data`]: crate::delete_data
    pub async fn forget(&self, info_hash: &str) -> TorrentResult<()> {
        lock(&self.layouts).remove(info_hash);
        let Some(torrent) = self.handle(info_hash) else {
            return Ok(());
        };
        self.session
            .delete(torrent.id().into(), false)
            .await
            .map_err(TorrentError::engine)
    }

    pub fn status(&self, info_hash: &str) -> Option<EngineStatus> {
        let torrent = self.handle(info_hash)?;
        let layout = lock(&self.layouts).get(info_hash).cloned()?;
        let stats = torrent.stats();
        // the size and the progress of the wanted files only
        let wanted = |index: &usize| matches!(layout.slots.get(*index), Some(Slot::File(_)));
        let done: u64 = stats
            .file_progress
            .iter()
            .enumerate()
            .filter(|(index, _)| wanted(index))
            .map(|(_, bytes)| *bytes)
            .sum();
        let total: u64 = torrent
            .with_metadata(|metadata| {
                metadata
                    .file_infos
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| wanted(index))
                    .map(|(_, file)| file.len)
                    .sum()
            })
            .unwrap_or(stats.total_bytes);
        // a torrent added paused is checked all the same: nothing is known before the end
        let state = match stats.state {
            TorrentStatsState::Initializing { .. } => EngineState::Checking,
            TorrentStatsState::Paused => EngineState::Paused,
            TorrentStatsState::Live if stats.finished => EngineState::Seeding,
            TorrentStatsState::Live => EngineState::Downloading,
            TorrentStatsState::Error => EngineState::Error,
        };
        let speed = |mbps: f64| (mbps.max(0.0) * 1024.0 * 1024.0) as u64;
        let live = stats.live.as_ref();
        let peers = live.map(|live| &live.snapshot.peer_stats);
        Some(EngineStatus {
            state,
            done: done.min(total),
            total,
            finished: stats.finished,
            received: live.map_or(0, |live| live.snapshot.fetched_bytes),
            uploaded: stats.uploaded_bytes,
            download_speed: live.map_or(0, |live| speed(live.download_speed.mbps)),
            upload_speed: live.map_or(0, |live| speed(live.upload_speed.mbps)),
            seeds: peers.map_or(0, |p| p.live_seeders),
            peers: peers.map_or(0, |p| p.live.saturating_sub(p.live_seeders)),
            error: stats.error,
        })
    }

    /// What the trackers of a torrent last answered; nothing while it is not announced. An
    /// error may hold the address of its tracker, with the passkey of the user.
    pub fn trackers(&self, info_hash: &str) -> Vec<(Url, TrackerReport)> {
        Id20::from_str(info_hash)
            .map(|info_hash| tracker_reports(self.peer_id, info_hash))
            .unwrap_or_default()
    }

    /// Once the files of a torrent have been checked, whether they are all there.
    /// `None` while the check runs.
    pub fn checked(&self, info_hash: &str) -> Option<bool> {
        let Some(torrent) = self.handle(info_hash) else {
            return Some(false);
        };
        let stats = torrent.stats();
        match stats.state {
            TorrentStatsState::Initializing { .. } => None,
            TorrentStatsState::Error => Some(false),
            TorrentStatsState::Live | TorrentStatsState::Paused => Some(stats.finished),
        }
    }

    /// The `.torrent` of a magnet link, read from the peers without downloading anything.
    pub async fn resolve_magnet(
        &self,
        magnet: &str,
        peers: Vec<SocketAddr>,
        timeout: Duration,
    ) -> TorrentResult<Vec<u8>> {
        let mut parsed = Magnet::parse(magnet).map_err(|_| TorrentError::InvalidMagnet)?;
        if parsed.as_id20().is_none() {
            return Err(TorrentError::InvalidMagnet);
        }
        if self.config.proxy.is_some() {
            parsed.trackers.retain(|tracker| is_http_tracker(tracker));
            if parsed.trackers.is_empty() && peers.is_empty() {
                return Err(TorrentError::NoHttpTracker);
            }
        }
        let options = AddTorrentOptions {
            list_only: true,
            initial_peers: (!peers.is_empty()).then_some(peers),
            ..AddTorrentOptions::default()
        };
        let add = AddTorrent::from_url(parsed.to_string());
        let response = tokio::time::timeout(timeout, self.session.add_torrent(add, Some(options)))
            .await
            .map_err(|_| TorrentError::MetadataTimeout)?
            .map_err(TorrentError::engine)?;
        match response {
            AddTorrentResponse::ListOnly(list) => Ok(list.torrent_bytes.to_vec()),
            _ => Err(TorrentError::Engine("unexpected answer to a magnet".into())),
        }
    }

    /// Stops every transfer and closes the session.
    pub async fn stop(&self) {
        // a torrent whose check is not over has nothing worth keeping
        // collected first: `status` takes the same lock
        let added: Vec<String> = lock(&self.layouts).keys().cloned().collect();
        let checked: Vec<String> = added
            .into_iter()
            .filter(|hash| {
                self.status(hash).is_some_and(|status| {
                    !matches!(status.state, EngineState::Checking | EngineState::Error)
                })
            })
            .collect();
        self.session.stop().await;
        for hash in checked {
            self.remember(&hash);
        }
    }
}

/// Peer id in the common form `-GD0300-…`: GameDweller announces itself as itself.
fn peer_id(version: &str) -> Id20 {
    let mut digits = version.split('.').map(|part| {
        part.bytes()
            .next()
            .filter(u8::is_ascii_digit)
            .unwrap_or(b'0')
    });
    let mut fingerprint = *b"-GD0000-";
    for slot in &mut fingerprint[3..6] {
        *slot = digits.next().unwrap_or(b'0');
    }
    librqbit::generate_peer_id(&fingerprint)
}

fn parts_path(data_dir: &Path, info_hash: &str) -> PathBuf {
    data_dir.join("parts").join(format!("{info_hash}.parts"))
}

fn bitfield_path(data_dir: &Path, info_hash: &str) -> PathBuf {
    data_dir.join("session").join(format!("{info_hash}.bitv"))
}

fn record_path(data_dir: &Path, info_hash: &str) -> PathBuf {
    data_dir.join("session").join(format!("{info_hash}.files"))
}

/// Size and modification time of every file written for a torrent.
fn fingerprint(layout: &Layout) -> String {
    layout
        .slots
        .iter()
        .filter_map(|slot| match slot {
            Slot::File(path) => Some(path.as_path()),
            _ => None,
        })
        .chain([layout.parts.as_path()])
        .map(|path| {
            std::fs::metadata(path)
                .and_then(|metadata| Ok((metadata.len(), metadata.modified()?)))
                .ok()
                .and_then(|(length, modified)| {
                    let age = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
                    Some(format!("{length} {}\n", age.as_nanos()))
                })
                .unwrap_or_else(|| "-\n".to_owned())
        })
        .collect()
}

fn layout_of(
    data_dir: &Path,
    meta: &Metainfo,
    folder: &Path,
    excluded: &HashSet<usize>,
    read_only: bool,
) -> Layout {
    let mut kept_aside = 0u64;
    let slots = meta
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            if file.padding {
                Slot::Padding
            } else if excluded.contains(&index) {
                let base = kept_aside;
                kept_aside = kept_aside.saturating_add(file.size);
                Slot::Parts(base)
            } else {
                // the segments are safe names: the path cannot leave the folder
                Slot::File(
                    file.path
                        .split('/')
                        .fold(folder.to_path_buf(), |path, part| path.join(part)),
                )
            }
        })
        .collect();
    Layout {
        slots,
        parts: parts_path(data_dir, &meta.info_hash),
        read_only,
    }
}

/// Deletes what the engine holds of a torrent that is no longer in it: the `.parts` file and
/// the checked pieces, and with `files` the downloaded files and their empty folders.
pub fn delete_data(
    data_dir: &Path,
    meta: &Metainfo,
    folder: &Path,
    files: bool,
) -> std::io::Result<()> {
    for path in [
        parts_path(data_dir, &meta.info_hash),
        bitfield_path(data_dir, &meta.info_hash),
        record_path(data_dir, &meta.info_hash),
        data_dir
            .join("session")
            .join(format!("{}.torrent", meta.info_hash)),
    ] {
        remove_if_there(&path)?;
    }
    if !files {
        return Ok(());
    }
    let layout = layout_of(data_dir, meta, folder, &HashSet::new(), false);
    let mut folders = HashSet::new();
    let mut failed = Ok(());
    for slot in &layout.slots {
        let Slot::File(path) = slot else {
            continue;
        };
        if let Err(error) = remove_if_there(path) {
            failed = Err(error);
        }
        folders.extend(
            path.ancestors()
                .skip(1)
                .take_while(|parent| *parent != folder && parent.starts_with(folder))
                .map(Path::to_path_buf),
        );
    }
    // the deepest first; a folder holding something else stays
    let mut folders: Vec<PathBuf> = folders.into_iter().collect();
    folders.sort_by_key(|path| std::cmp::Reverse(path.as_os_str().len()));
    for path in folders {
        std::fs::remove_dir(path).ok();
    }
    failed
}

fn remove_if_there(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests;
