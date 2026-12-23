//! The flow common to the clients, on a client in memory.

use std::sync::Mutex;

use async_trait::async_trait;
use gd_common::sync::lock;

use super::*;
use crate::{AddOptions, ClientInfo, TorrentFile, TorrentSource, Tracker, TransferState};

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

/// A client whose check finds `progress` of the files.
#[derive(Default)]
struct Fake {
    progress: f64,
    present: Mutex<bool>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn record(&self, call: &str) {
        lock(&self.calls).push(call.to_owned());
    }
}

#[async_trait]
impl TorrentClient for Fake {
    async fn test(&self) -> ClientResult<ClientInfo> {
        Err(ClientError::Auth)
    }
    async fn ensure_category(&self, _category: &str) -> ClientResult<()> {
        Ok(())
    }
    async fn add(&self, _source: TorrentSource, _options: &AddOptions) -> ClientResult<()> {
        Ok(())
    }
    async fn files(&self, _hash: &str) -> ClientResult<Vec<TorrentFile>> {
        Ok(Vec::new())
    }
    async fn trackers(&self, _hash: &str) -> ClientResult<Vec<Tracker>> {
        Ok(Vec::new())
    }
    async fn set_file_priority(&self, _: &str, _: &[usize], _: u8) -> ClientResult<()> {
        Ok(())
    }
    async fn start(&self, _hash: &str) -> ClientResult<()> {
        self.record("start");
        Ok(())
    }
    async fn stop(&self, _hash: &str) -> ClientResult<()> {
        Ok(())
    }
    async fn statuses(&self, _hashes: &[String]) -> ClientResult<Vec<TorrentStatus>> {
        Ok(lock(&self.present)
            .then(|| TorrentStatus {
                hash: HASH.into(),
                name: "Game".into(),
                state: TransferState::Paused,
                raw_state: "paused".into(),
                progress: self.progress,
                download_speed: 0,
                eta_seconds: None,
                size: 1,
                save_path: String::new(),
                content_path: None,
                category: String::new(),
                ratio: None,
                upload_speed: None,
                seeds: None,
                peers: None,
                swarm_seeds: None,
                swarm_peers: None,
                stopped: true,
            })
            .into_iter()
            .collect())
    }
    async fn remove(&self, _hash: &str, delete_files: bool) -> ClientResult<()> {
        self.record(if delete_files {
            "remove with files"
        } else {
            "remove"
        });
        *lock(&self.present) = false;
        Ok(())
    }
}

#[async_trait]
impl SeedSteps for Fake {
    async fn add_paused(&self, _request: &SeedRequest) -> ClientResult<()> {
        self.record("add");
        *lock(&self.present) = true;
        Ok(())
    }
    async fn recheck(&self, _hash: &str) -> ClientResult<()> {
        self.record("recheck");
        Ok(())
    }
    fn is_checking(&self, raw_state: &str) -> bool {
        raw_state == "checking"
    }
    fn pace(&self) -> Pace {
        Pace {
            poll: Duration::from_millis(1),
            start: Duration::from_millis(10),
            limit: Duration::from_secs(5),
        }
    }
}

fn request() -> SeedRequest {
    SeedRequest {
        file: Vec::new(),
        file_name: "game.torrent".into(),
        hash: HASH.into(),
        save_path: "/games".into(),
        tag: "Tracker".into(),
    }
}

#[tokio::test]
async fn a_complete_torrent_is_started() {
    let client = Fake {
        progress: 1.0,
        ..Fake::default()
    };
    run(&client, &request()).await.unwrap();
    assert_eq!(*lock(&client.calls), ["add", "recheck", "start"]);
}

#[tokio::test]
async fn an_incomplete_one_is_removed_without_its_files() {
    let client = Fake {
        progress: 0.99,
        ..Fake::default()
    };
    let outcome = run(&client, &request()).await;
    assert_eq!(outcome, Err(ClientError::Incomplete));
    assert_eq!(*lock(&client.calls), ["add", "recheck", "remove"]);
}

#[tokio::test]
async fn a_torrent_already_there_is_never_touched() {
    let client = Fake {
        present: Mutex::new(true),
        ..Fake::default()
    };
    let outcome = run(&client, &request()).await;
    assert_eq!(outcome, Err(ClientError::AlreadyThere));
    assert!(lock(&client.calls).is_empty());
}
