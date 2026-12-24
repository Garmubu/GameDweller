//! Real transfers between engines on this computer.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::{JoinHandle, JoinSet};

use super::*;

pub(crate) const NAME: &str = "Pokémon – Édition été";

/// A temporary folder, removed with what it holds.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "gd-torrent-{unique}-{}",
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn join(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

pub(crate) fn config(data: &Folder, proxy: Option<String>) -> EngineConfig {
    EngineConfig {
        data_dir: data.0.clone(),
        version: "0.3.0".into(),
        listen_ip: Ipv4Addr::LOCALHOST.into(),
        port: 0,
        upnp: false,
        download_limit: None,
        upload_limit: None,
        proxy,
        discovery: false,
    }
}

pub(crate) fn content(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|i| (i % 251) as u8 ^ seed ^ (i / 4096) as u8)
        .collect()
}

pub(crate) fn files() -> [(&'static str, Vec<u8>); 3] {
    [
        ("données.bin", content(1, 100_000)),
        ("setup.exe", content(2, 20_000)),
        ("zone.bin", content(3, 100_000)),
    ]
}

/// A folder holding the files of the test torrent, and the torrent.
pub(crate) async fn source() -> (Folder, Metainfo) {
    let folder = Folder::new();
    let meta = torrent_in(&folder, NAME).await;
    (folder, meta)
}

/// Writes the files of the test torrent under `name` and builds the torrent.
pub(crate) async fn torrent_in(folder: &Folder, name: &str) -> Metainfo {
    std::fs::create_dir_all(folder.join(name)).unwrap();
    for (file, bytes) in files() {
        std::fs::write(folder.join(name).join(file), bytes).unwrap();
    }
    let torrent = create_torrent(
        &folder.join(name),
        CreateTorrentOptions {
            name: None,
            trackers: Vec::new(),
            piece_length: Some(32 * 1024),
        },
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap()
    .as_bytes()
    .unwrap();
    Metainfo::parse(&torrent).unwrap()
}

fn request(meta: &Metainfo, folder: &Folder, peers: Vec<SocketAddr>) -> AddRequest {
    AddRequest {
        torrent: meta.clone(),
        folder: folder.0.clone(),
        excluded: HashSet::new(),
        paused: false,
        read_only: false,
        peers,
    }
}

fn index_of(meta: &Metainfo, name: &str) -> usize {
    meta.files
        .iter()
        .position(|file| file.path.ends_with(name))
        .unwrap()
}

/// An engine sharing the source folder, with its address.
pub(crate) async fn seeder(
    data: &Folder,
    source: &Folder,
    meta: &Metainfo,
) -> (Engine, SocketAddr) {
    let engine = Engine::start(config(data, None)).await.unwrap();
    let mut share = request(meta, source, Vec::new());
    share.read_only = true;
    engine.add(share).await.unwrap();
    wait(&engine, &meta.info_hash, |s| s.finished).await;
    let address = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), engine.port().unwrap());
    (engine, address)
}

async fn wait(engine: &Engine, hash: &str, done: impl Fn(&EngineStatus) -> bool) -> EngineStatus {
    let start = Instant::now();
    loop {
        let status = engine.status(hash).unwrap();
        if done(&status) {
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{status:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub(crate) fn assert_files(folder: &Folder, excluded: &str) {
    for (name, bytes) in files() {
        let path = folder.join(NAME).join(name);
        if name == excluded {
            assert!(!path.exists(), "{name} must not be on the disk");
        } else {
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_left_out_is_never_written_and_its_pieces_are_still_shared() {
    let (source, meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source, &meta).await;

    let (data, target) = (Folder::new(), Folder::new());
    let engine = Engine::start(config(&data, None)).await.unwrap();
    let mut download = request(&meta, &target, vec![address]);
    download.excluded = HashSet::from([index_of(&meta, "setup.exe")]);
    engine.add(download.clone()).await.unwrap();
    let status = wait(&engine, &meta.info_hash, |s| s.finished).await;
    assert_eq!(status.done, status.total);
    assert_eq!(status.total, 200_000);
    assert_files(&target, "setup.exe");
    assert!(parts_path(&data.0, &meta.info_hash).exists());
    seed.stop().await;

    // the pieces shared with the file left out can be sent to another peer
    let (other_data, other) = (Folder::new(), Folder::new());
    let third = Engine::start(config(&other_data, None)).await.unwrap();
    let relay = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), engine.port().unwrap());
    let mut second = request(&meta, &other, vec![relay]);
    second.excluded = download.excluded.clone();
    third.add(second).await.unwrap();
    wait(&third, &meta.info_hash, |s| s.finished).await;
    assert_files(&other, "setup.exe");
    third.stop().await;
    engine.stop().await;

    // a restart finds the download again, without any peer
    let engine = Engine::start(config(&data, None)).await.unwrap();
    download.peers.clear();
    engine.add(download.clone()).await.unwrap();
    wait(&engine, &meta.info_hash, |s| s.finished).await;
    engine.stop().await;

    // a file changed in between is noticed
    let changed = target.join(NAME).join("données.bin");
    let mut bytes = std::fs::read(&changed).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&changed, bytes).unwrap();
    let engine = Engine::start(config(&data, None)).await.unwrap();
    engine.add(download).await.unwrap();
    let status = wait(&engine, &meta.info_hash, |s| {
        s.state != EngineState::Checking
    })
    .await;
    assert!(!status.finished);

    // removal leaves nothing
    engine.forget(&meta.info_hash).await.unwrap();
    delete_data(&data.0, &meta, &target.0, true).unwrap();
    assert!(!target.join(NAME).exists());
    assert!(!parts_path(&data.0, &meta.info_hash).exists());
    engine.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_only_shared_are_never_touched() {
    let (source, meta) = source().await;
    let changed = source.join(NAME).join("zone.bin");
    let mut bytes = std::fs::read(&changed).unwrap();
    bytes[50_000] ^= 1;
    std::fs::write(&changed, &bytes).unwrap();
    std::fs::remove_file(source.join(NAME).join("setup.exe")).unwrap();

    let data = Folder::new();
    let engine = Engine::start(config(&data, None)).await.unwrap();
    let mut share = request(&meta, &source, Vec::new());
    share.read_only = true;
    share.paused = true;
    engine.add(share).await.unwrap();
    let start = Instant::now();
    let status = loop {
        let status = engine.status(&meta.info_hash).unwrap();
        // the check of a paused torrent ends with the size of what it found
        if status.done > 0 {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{status:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(!status.finished);
    assert_eq!(std::fs::read(&changed).unwrap(), bytes);
    assert!(!source.join(NAME).join("setup.exe").exists());
    engine.stop().await;
}

/// A SOCKS5 proxy without password, counting the connections it carries.
struct Proxy {
    url: String,
    connections: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

async fn carry(mut client: TcpStream) -> std::io::Result<()> {
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    let mut methods = vec![0u8; usize::from(head[1])];
    client.read_exact(&mut methods).await?;
    client.write_all(&[5, 0]).await?;
    let mut request = [0u8; 10];
    // connect to an IPv4 address
    client.read_exact(&mut request).await?;
    let ip = Ipv4Addr::new(request[4], request[5], request[6], request[7]);
    let port = u16::from_be_bytes([request[8], request[9]]);
    let mut server = TcpStream::connect((ip, port)).await?;
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

async fn proxy() -> Proxy {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("socks5h://{}", listener.local_addr().unwrap());
    let connections = Arc::new(AtomicUsize::new(0));
    let counter = connections.clone();
    let task = tokio::spawn(async move {
        // dropped with the task: stopping the proxy cuts its connections
        let mut carried = JoinSet::new();
        while let Ok((client, _)) = listener.accept().await {
            counter.fetch_add(1, Ordering::Relaxed);
            carried.spawn(carry(client));
        }
    });
    Proxy {
        url,
        connections,
        task,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_carries_everything_and_nothing_goes_around_it() {
    let (source, meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source, &meta).await;

    let proxy = proxy().await;
    let (data, target) = (Folder::new(), Folder::new());
    let engine = Engine::start(config(&data, Some(proxy.url.clone())))
        .await
        .unwrap();
    // no incoming connection with a proxy
    assert_eq!(engine.port(), None);
    engine
        .add(request(&meta, &target, vec![address]))
        .await
        .unwrap();
    wait(&engine, &meta.info_hash, |s| s.finished).await;
    assert!(proxy.connections.load(Ordering::Relaxed) > 0);
    engine.forget(&meta.info_hash).await.unwrap();
    delete_data(&data.0, &meta, &target.0, true).unwrap();

    // without the proxy, nothing is received
    proxy.task.abort();
    tokio::time::sleep(Duration::from_millis(200)).await;
    engine
        .add(request(&meta, &target, vec![address]))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let status = engine.status(&meta.info_hash).unwrap();
    assert!(!status.finished);
    assert_eq!(status.done, 0);

    // a magnet with no HTTP tracker cannot go through a proxy
    let magnet = format!(
        "magnet:?xt=urn:btih:{}&tr=udp://tracker.example:80",
        meta.info_hash
    );
    assert!(matches!(
        engine
            .resolve_magnet(&magnet, Vec::new(), Duration::from_secs(5))
            .await,
        Err(TorrentError::NoHttpTracker)
    ));
    engine.stop().await;
    seed.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_file_list_of_a_magnet_is_read_without_downloading() {
    let (source, meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source, &meta).await;
    let data = Folder::new();
    let engine = Engine::start(config(&data, None)).await.unwrap();
    let magnet = format!("magnet:?xt=urn:btih:{}", meta.info_hash);
    let torrent = engine
        .resolve_magnet(&magnet, vec![address], Duration::from_secs(30))
        .await
        .unwrap();
    let read = Metainfo::parse(&torrent).unwrap();
    assert_eq!(read.info_hash, meta.info_hash);
    assert_eq!(read.files, meta.files);
    assert!(!engine.contains(&meta.info_hash));
    engine.stop().await;
    seed.stop().await;
}

/// An HTTP tracker without peers, announcing `counts` (bencoded), and the number of
/// announces it received.
pub(crate) async fn tracker(counts: &str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/announce", listener.local_addr().unwrap());
    let announces = Arc::new(AtomicUsize::new(0));
    let counter = announces.clone();
    let body = format!("d{counts}8:intervali1800e5:peers0:e");
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            counter.fetch_add(1, Ordering::Relaxed);
            let mut buffer = [0u8; 2048];
            let _read = socket.read(&mut buffer).await;
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).await.ok();
        }
    });
    (url, announces)
}

/// A UDP tracker without peers, announcing 7 seeds and 9 other peers.
pub(crate) async fn udp_tracker() -> String {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let url = format!("udp://{}/announce", socket.local_addr().unwrap());
    tokio::spawn(async move {
        let mut request = [0u8; 2048];
        while let Ok((_, from)) = socket.recv_from(&mut request).await {
            // the action (connect, then announce) and the transaction are sent back
            let mut answer = request[8..16].to_vec();
            if request[11] == 0 {
                answer.extend_from_slice(&1u64.to_be_bytes());
            } else {
                for value in [1800u32, 9, 7] {
                    answer.extend_from_slice(&value.to_be_bytes());
                }
            }
            socket.send_to(&answer, from).await.ok();
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_torrent_uses_its_first_tracker_only() {
    let (source, meta) = source().await;
    let (first, first_announces) = tracker("").await;
    let (second, second_announces) = tracker("").await;
    // the same files, marked private
    let mut bytes = meta.with_trackers(|_| true);
    bytes.truncate(bytes.len() - 2);
    bytes.extend_from_slice(b"7:privatei1eee");
    let mut private = Metainfo::parse(&bytes).unwrap();
    private.trackers = vec![first, second];
    assert!(private.private);
    let data = Folder::new();
    let engine = Engine::start(config(&data, None)).await.unwrap();
    engine
        .add(request(&private, &source, Vec::new()))
        .await
        .unwrap();
    let start = Instant::now();
    while first_announces.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(30));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(second_announces.load(Ordering::Relaxed), 0);
    engine.stop().await;
}
