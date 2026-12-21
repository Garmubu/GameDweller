//! The queue and the sharing limits, with real transfers on this computer.

use std::net::Ipv4Addr;

use super::*;
use crate::engine::tests::{Folder, config, seeder, source, torrent_in};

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
    builtin.tick().await.unwrap();
    builtin.tick().await.unwrap();
    assert_eq!(
        builtin.views().await.unwrap()[0].state,
        BuiltinState::Seeding
    );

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
