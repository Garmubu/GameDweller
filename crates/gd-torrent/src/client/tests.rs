//! The queue and the sharing limits, with real transfers on this computer.

use std::net::Ipv4Addr;

use super::*;
use crate::engine::tests::{Folder, config, seeder, source, torrent_in, tracker, udp_tracker};

fn options() -> AddOptions {
    AddOptions {
        category: String::new(),
        tags: Vec::new(),
        stopped: false,
        stop_after_metadata: false,
        info_hash: None,
    }
}

async fn client(
    db: &Database,
    data: &Folder,
    target: &Folder,
    peers: Vec<SocketAddr>,
) -> Arc<Builtin> {
    let mut settings = BuiltinConfig::new(config(data, None));
    settings.folder = Some(target.0.clone());
    settings.peers = peers;
    settings.requeue_after = Duration::from_millis(1500);
    Arc::new(Builtin::start(db.clone(), settings).await.unwrap())
}

async fn add(client: &Builtin, meta: &Metainfo) {
    let source = TorrentSource::File {
        name: "test.torrent".into(),
        bytes: meta.with_trackers(|_| true),
    };
    client.add(source, &options()).await.unwrap();
}

/// Ticks until the torrents are as expected.
async fn until(client: &Arc<Builtin>, done: impl Fn(&[BuiltinView]) -> bool) -> Vec<BuiltinView> {
    let start = Instant::now();
    loop {
        client.tick().await.unwrap();
        let views = client.views().await.unwrap();
        if done(&views) {
            return views;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{views:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn states(views: &[BuiltinView]) -> Vec<BuiltinState> {
    views.iter().map(|view| view.state).collect()
}

#[test]
fn proxy_addresses_are_checked_and_accounts_encoded() {
    assert_eq!(
        proxy_url("10.0.0.1:1080", "", "").unwrap(),
        "socks5h://10.0.0.1:1080"
    );
    assert_eq!(
        proxy_url("vpn.example:1080", "me@x", "p:/@").unwrap(),
        "socks5h://me%40x:p%3A%2F%40@vpn.example:1080"
    );
    for wrong in [
        "",
        "vpn.example",
        "a:b@host:1080",
        "host:1080/path",
        "host:0",
    ] {
        assert!(proxy_url(wrong, "", "").is_err(), "{wrong}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_download_at_a_time_in_queue_order() {
    use BuiltinState::{Downloading, Paused, Stalled, Waiting};
    let db = Database::in_memory().await.unwrap();
    let (data, target, sources) = (Folder::new(), Folder::new(), Folder::new());
    let client = client(&db, &data, &target, Vec::new()).await;
    let mut hashes = Vec::new();
    for name in ["one", "two", "three"] {
        let meta = torrent_in(&sources, name).await;
        add(&client, &meta).await;
        hashes.push(meta.info_hash);
    }
    let active = |state: BuiltinState| matches!(state, Downloading | Stalled);
    let views = until(&client, |v| active(v[0].state)).await;
    assert_eq!(states(&views)[1..], [Waiting, Waiting]);
    assert_eq!(views[2].rank, Some(3));

    client.download_now(&hashes[2]).await.unwrap();
    let views = until(&client, |v| {
        v[0].info_hash == hashes[2] && active(v[0].state)
    })
    .await;
    assert_eq!(states(&views)[1..], [Waiting, Waiting]);

    // nothing arrives: its place goes to the next one
    until(&client, |v| {
        v[0].info_hash == hashes[0] && active(v[0].state)
    })
    .await;

    client.pause(&hashes[0]).await.unwrap();
    let views = until(&client, |v| active(v[1].state)).await;
    assert_eq!(views[0].state, Paused);
    assert_eq!(views[0].rank, None);

    client.delete(&hashes[0], true).await.unwrap();
    assert_eq!(client.views().await.unwrap().len(), 2);
    client.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sharing_stops_at_the_ratio_and_stays_stopped() {
    let (source_folder, meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source_folder, &meta).await;
    let db = Database::in_memory().await.unwrap();
    let (data, target) = (Folder::new(), Folder::new());
    let builtin = client(&db, &data, &target, vec![address]).await;
    add(&builtin, &meta).await;
    until(&builtin, |v| v[0].state == BuiltinState::Seeding).await;
    let status = &builtin
        .statuses(std::slice::from_ref(&meta.info_hash))
        .await
        .unwrap()[0];
    assert_eq!(status.state, TransferState::Completed);
    assert!(status.content_path.as_deref().unwrap().ends_with("été"));
    seed.stop().await;

    // another peer takes the whole torrent from the client: the ratio is reached
    let (other_data, other) = (Folder::new(), Folder::new());
    let peer = Engine::start(config(&other_data, None)).await.unwrap();
    let port = builtin.engine.port().unwrap();
    peer.add(AddRequest {
        torrent: meta.clone(),
        folder: other.0.clone(),
        excluded: HashSet::new(),
        paused: false,
        read_only: false,
        peers: vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)],
    })
    .await
    .unwrap();
    let views = until(&builtin, |v| v[0].state == BuiltinState::Completed).await;
    assert!(views[0].ratio >= 1.0, "{views:?}");
    peer.stop().await;
    builtin.stop().await;

    // still finished after a restart, and not shared again
    let builtin = client(&db, &data, &target, Vec::new()).await;
    let views = until(&builtin, |v| !v.is_empty()).await;
    assert_eq!(views[0].state, BuiltinState::Completed);

    // shared again by hand: no limit any more
    builtin.set_sharing(&meta.info_hash, true).await.unwrap();
    until(&builtin, |v| v[0].state == BuiltinState::Seeding).await;

    // files deleted by hand are not downloaded again
    builtin.pause(&meta.info_hash).await.unwrap();
    builtin.stop().await;
    let builtin = client(&db, &data, &target, Vec::new()).await;
    std::fs::remove_dir_all(target.join(&views_name(&builtin).await)).unwrap();
    builtin.resume(&meta.info_hash).await.unwrap();
    until(&builtin, |v| v[0].state == BuiltinState::Completed).await;
    builtin.delete(&meta.info_hash, true).await.unwrap();
    assert!(builtin.views().await.unwrap().is_empty());
    builtin.stop().await;
}

async fn views_name(client: &Builtin) -> String {
    builtin_torrents::list(&client.db).await.unwrap()[0]
        .root
        .clone()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_magnet_gets_its_files_then_waits_to_be_started() {
    let (source_folder, meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source_folder, &meta).await;
    let db = Database::in_memory().await.unwrap();
    let (data, target) = (Folder::new(), Folder::new());
    let builtin = client(&db, &data, &target, vec![address]).await;
    // a folder of the same name is already there: the files go beside it
    std::fs::create_dir_all(target.join(&meta.name)).unwrap();
    let magnet = TorrentSource::Magnet(format!("magnet:?xt=urn:btih:{}&dn=Jeu", meta.info_hash));
    let mut stopped = options();
    stopped.stop_after_metadata = true;
    stopped.info_hash = Some(meta.info_hash.clone());
    builtin.add(magnet, &stopped).await.unwrap();
    assert!(builtin.files(&meta.info_hash).await.unwrap().is_empty());
    until(&builtin, |v| v[0].state == BuiltinState::Paused).await;
    let files = builtin.files(&meta.info_hash).await.unwrap();
    assert_eq!(files.len(), 3);
    assert!(files[0].name.contains(" (2)/"), "{files:?}");

    let left_out: Vec<usize> = files
        .iter()
        .filter(|file| file.name.ends_with(".exe"))
        .map(|file| file.index)
        .collect();
    builtin
        .set_file_priority(&meta.info_hash, &left_out, 0)
        .await
        .unwrap();
    builtin.start(&meta.info_hash).await.unwrap();
    let views = until(&builtin, |v| v[0].finished_at.is_some()).await;
    assert_eq!(views[0].size, 200_000);
    let folder = target.join(&format!("{} (2)", meta.name));
    assert!(!folder.join("setup.exe").exists());
    assert!(folder.join("zone.bin").exists());
    builtin.stop().await;
    seed.stop().await;
}

#[tokio::test]
async fn files_already_there_are_shared_only_when_complete() {
    let db = Database::in_memory().await.unwrap();
    let (data, target, games) = (Folder::new(), Folder::new(), Folder::new());
    let meta = torrent_in(&games, "shared").await;
    let builtin = client(&db, &data, &target, Vec::new()).await;
    let request = SeedRequest {
        file: meta.with_trackers(|_| true),
        file_name: "shared.torrent".into(),
        hash: meta.info_hash.clone(),
        save_path: games.0.display().to_string(),
        tag: "Tracker".into(),
    };
    let file = |index: usize| {
        meta.files[index]
            .path
            .split('/')
            .fold(games.0.clone(), |path, part| path.join(part))
    };

    // one byte changed: abandoned, the files are left as they are
    let original = std::fs::read(file(0)).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    std::fs::write(file(0), &changed).unwrap();
    assert_eq!(
        builtin.seed_existing(&request).await,
        Err(ClientError::Incomplete)
    );
    assert_eq!(std::fs::read(file(0)).unwrap(), changed);
    assert!(builtin.views().await.unwrap().is_empty());

    std::fs::write(file(0), &original).unwrap();
    builtin.seed_existing(&request).await.unwrap();
    assert_eq!(
        builtin.seed_existing(&request).await,
        Err(ClientError::AlreadyThere)
    );
    until(&builtin, |v| states(v) == [BuiltinState::Seeding]).await;
    // removing it never removes the files, even when asked to
    builtin.delete(&meta.info_hash, true).await.unwrap();
    assert_eq!(std::fs::read(file(0)).unwrap(), original);

    // files changed between two starts: the cross-seed goes, the files stay
    builtin.seed_existing(&request).await.unwrap();
    builtin.stop().await;
    std::fs::write(file(0), &changed).unwrap();
    let builtin = client(&db, &data, &target, Vec::new()).await;
    until(&builtin, |v| v.is_empty()).await;
    assert_eq!(std::fs::read(file(0)).unwrap(), changed);
    builtin.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn seeds_and_peers_are_told_connected_and_announced() {
    const PASSKEY: &str = "0123456789abcdef";
    let (source_folder, mut meta) = source().await;
    let seed_data = Folder::new();
    let (seed, address) = seeder(&seed_data, &source_folder, &meta).await;
    let (working, _) = tracker("8:completei120e10:incompletei40e").await;
    // it answers, without telling how many peers it knows
    let (silent, _) = tracker("").await;
    let udp = udp_tracker().await;
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let failing = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let with_passkey = |url: &str| format!("{url}/{PASSKEY}");
    meta.trackers = [&working, &silent, &udp, &failing]
        .map(|url| with_passkey(url))
        .to_vec();

    let db = Database::in_memory().await.unwrap();
    let (data, target) = (Folder::new(), Folder::new());
    let mut settings = BuiltinConfig::new(config(&data, None));
    settings.folder = Some(target.0.clone());
    settings.peers = vec![address];
    // slow enough to be seen
    settings.engine.download_limit = Some(40_000);
    let builtin = Arc::new(Builtin::start(db, settings).await.unwrap());
    assert!(builtin.port().is_some());
    add(&builtin, &meta).await;
    // not running yet: nothing is known of its peers
    let waiting = builtin.views().await.unwrap().remove(0);
    assert_eq!((waiting.seeds, waiting.swarm_seeds), (None, None));
    let before = builtin.trackers(&meta.info_hash).await.unwrap();
    assert_eq!(before.len(), 4);
    assert!(before.iter().all(|tracker| tracker.state.is_none()));

    let mut found = until(&builtin, |v| {
        v[0].seeds == Some(1) && v[0].swarm_seeds == Some(120) && v[0].tracker_error.is_some()
    })
    .await;
    let view = found.remove(0);
    assert_eq!(view.peers, Some(0));
    assert_eq!(view.swarm_peers, Some(40));
    assert!(!view.tracker_error.unwrap().contains(PASSKEY));
    let statuses = builtin
        .statuses(std::slice::from_ref(&meta.info_hash))
        .await
        .unwrap();
    assert_eq!(statuses[0].seeds, Some(1));
    assert_eq!(statuses[0].swarm_seeds, Some(120));

    let start = Instant::now();
    let trackers = loop {
        let trackers = builtin.trackers(&meta.info_hash).await.unwrap();
        if trackers
            .iter()
            .all(|t| t.state.is_some_and(|state| state != TrackerState::Waiting))
        {
            break trackers;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{trackers:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let counts: Vec<_> = trackers
        .iter()
        .map(|t| (t.state.unwrap(), t.seeds, t.peers))
        .collect();
    assert_eq!(
        counts,
        [
            (TrackerState::Working, Some(120), Some(40)),
            (TrackerState::Working, None, None),
            (TrackerState::Working, Some(7), Some(9)),
            (TrackerState::Error, None, None),
        ]
    );
    assert!(!format!("{trackers:?}").contains(PASSKEY), "{trackers:?}");
    assert_eq!(trackers[3].site, failing);

    // paused, it is no longer announced
    builtin.pause(&meta.info_hash).await.unwrap();
    until(&builtin, |v| {
        v[0].seeds.is_none() && v[0].swarm_seeds.is_none()
    })
    .await;
    builtin.stop().await;
    seed.stop().await;
}

#[test]
fn the_trackers_of_a_magnet_are_read() {
    let magnet = "magnet:?xt=urn:btih:00&tr=udp%3A%2F%2Fa.org%3A80&dn=x&tr=https://b.org/k";
    assert_eq!(
        magnet_trackers(magnet),
        ["udp://a.org:80", "https://b.org/k"]
    );
}
