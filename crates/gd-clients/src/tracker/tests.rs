//! The peers, the exchanges and the trackers of a torrent, for the four clients.

use serde_json::{Value, json};

use super::*;
use crate::test_server::{Response, Server};
use crate::{ClientConfig, ClientKind, connect};

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
const PASSKEY: &str = "fedcba9876543210fedcba9876543210";

/// Seeds and peers connected, then announced, upload speed and ratio.
type Values = (
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<f64>,
);
const TOLD: Values = (Some(3), Some(5), Some(120), Some(40), Some(700), Some(0.25));
const NOT_TOLD: Values = (Some(0), Some(0), None, None, Some(0), None);

fn announce() -> String {
    format!("https://tracker.org/announce/{PASSKEY}?uid={PASSKEY}")
}

fn tracker(site: &str, state: Option<TrackerState>, counts: Option<(i64, i64)>) -> Tracker {
    Tracker {
        site: site.into(),
        state,
        seeds: counts.map(|(seeds, _)| seeds),
        peers: counts.map(|(_, peers)| peers),
        message: None,
    }
}

/// A tracker that works, one that fails and one not contacted yet.
fn three_trackers() -> Vec<Tracker> {
    let mut failing = tracker("udp://down.org:1337", Some(TrackerState::Error), None);
    failing.message = Some("Connection failed https://tracker.org".into());
    vec![
        tracker(
            "https://tracker.org",
            Some(TrackerState::Working),
            Some((120, 40)),
        ),
        failing,
        tracker("http://later.org", Some(TrackerState::Waiting), None),
    ]
}

/// Asks a client answering `answers` (the first whose key is in the request) for the
/// torrent and its trackers.
async fn ask(kind: ClientKind, answers: Vec<(&'static str, Value)>) -> (Values, Vec<Tracker>) {
    let server = Server::start(move |request| {
        let asked = format!("{} {}", request.path, request.text());
        match answers.iter().find(|(key, _)| asked.contains(key)) {
            Some((_, Value::String(text))) => Response::text(200, text),
            Some((_, value)) => Response::json(value.clone()),
            None => Response::status(500),
        }
    })
    .await;
    let client = connect(ClientConfig {
        kind,
        url: server.url.clone(),
        username: Some("user".into()),
        password: Some("password".into()),
        ..ClientConfig::default()
    })
    .unwrap();
    let list = client.statuses(&[HASH.to_owned()]).await.unwrap();
    assert_eq!(list.len(), 1, "{kind:?}");
    let t = &list[0];
    let values = (
        t.seeds,
        t.peers,
        t.swarm_seeds,
        t.swarm_peers,
        t.upload_speed,
        t.ratio,
    );
    let trackers = client.trackers(HASH).await.unwrap();
    assert!(!format!("{trackers:?}").contains(PASSKEY), "{trackers:?}");
    (values, trackers)
}

#[tokio::test]
async fn qbittorrent() {
    let login = || {
        [
            ("auth/login", json!("Ok.")),
            ("webapiVersion", json!("2.11.4")),
        ]
    };
    let mut answers = login().to_vec();
    answers.push((
        "torrents/info",
        json!([{ "hash": HASH, "state": "downloading", "num_seeds": 3, "num_leechs": 5,
                 "num_complete": 120, "num_incomplete": 40, "upspeed": 700, "ratio": 0.25 }]),
    ));
    answers.push((
        "torrents/trackers",
        json!([
            { "url": "** [DHT] **", "status": 2, "num_seeds": 9 },
            { "url": announce(), "status": 2, "num_seeds": 120, "num_leeches": 40 },
            { "url": format!("udp://down.org:1337/{PASSKEY}"), "status": 4, "num_seeds": -1,
              "num_leeches": -1, "msg": format!("Connection failed {}", announce()) },
            { "url": "http://later.org/a", "status": 1, "num_seeds": -1, "num_leeches": -1 },
        ]),
    ));
    assert_eq!(
        ask(ClientKind::QBittorrent, answers).await,
        (TOLD, three_trackers())
    );

    let mut answers = login().to_vec();
    answers.push((
        "torrents/info",
        json!([{ "hash": HASH, "state": "downloading", "num_seeds": 0, "num_leechs": 0,
                 "num_complete": -1, "num_incomplete": -1, "upspeed": 0, "ratio": -1 }]),
    ));
    answers.push(("torrents/trackers", json!([])));
    assert_eq!(
        ask(ClientKind::QBittorrent, answers).await,
        (NOT_TOLD, Vec::new())
    );
}

#[tokio::test]
async fn transmission() {
    let answer =
        |torrent: Value| json!({ "result": "success", "arguments": { "torrents": [torrent] } });
    let session = json!({ "result": "success",
        "arguments": { "version": "4.0.6", "rpc-version": 17, "download-dir": "/dl" } });
    let told = json!({
        "hashString": HASH, "name": "Game", "status": 4, "peersSendingToUs": 3,
        "peersGettingFromUs": 5, "rateUpload": 700, "uploadRatio": 0.25,
        "trackerStats": [
            { "announce": announce(), "seederCount": 120, "leecherCount": 40,
              "hasAnnounced": true, "lastAnnounceSucceeded": true },
            { "announce": format!("udp://down.org:1337/{PASSKEY}"), "seederCount": -1,
              "leecherCount": -1, "hasAnnounced": true,
              "lastAnnounceResult": format!("Connection failed {}", announce()) },
            { "announce": "http://later.org/a", "seederCount": -1, "leecherCount": -1 },
        ],
    });
    let answers = vec![
        ("session-get", session.clone()),
        ("torrent-get", answer(told)),
    ];
    assert_eq!(
        ask(ClientKind::Transmission, answers).await,
        (TOLD, three_trackers())
    );

    // -2: infinite ratio
    let quiet = json!({ "hashString": HASH, "status": 4, "peersGettingFromUs": 0,
                        "rateUpload": 0, "uploadRatio": -2 });
    let answers = vec![("session-get", session), ("torrent-get", answer(quiet))];
    assert_eq!(
        ask(ClientKind::Transmission, answers).await,
        (NOT_TOLD, Vec::new())
    );
}

#[tokio::test]
async fn deluge() {
    let answers = |torrent: Value, trackers: Value| {
        let mut all = serde_json::Map::new();
        all.insert(HASH.into(), torrent);
        vec![
            (
                "core.get_torrents_status",
                json!({ "result": all, "error": null }),
            ),
            (
                "core.get_torrent_status",
                json!({ "result": trackers, "error": null }),
            ),
            ("", json!({ "result": true, "error": null })),
        ]
    };
    let told = answers(
        json!({ "hash": HASH, "state": "Downloading", "num_seeds": 3, "num_peers": 5,
                "total_seeds": 120, "total_peers": 40, "upload_payload_rate": 700.0,
                "ratio": 0.25 }),
        json!({ "trackers": [{ "url": announce() },
                             { "url": format!("http://later.org/{PASSKEY}") }],
                "tracker_host": "tracker.org", "total_seeds": 120, "total_peers": 40,
                "tracker_status": format!("Error: refused {}", announce()) }),
    );
    let mut refused = tracker(
        "https://tracker.org",
        Some(TrackerState::Error),
        Some((120, 40)),
    );
    refused.message = Some("refused https://tracker.org".into());
    // the state of the other trackers is not told
    let others = tracker("http://later.org", None, None);
    assert_eq!(
        ask(ClientKind::Deluge, told).await,
        (TOLD, vec![refused, others])
    );

    let quiet = answers(
        json!({ "hash": HASH, "state": "Downloading", "num_peers": 0, "total_seeds": -1,
                "total_peers": -1, "upload_payload_rate": 0, "ratio": -1.0 }),
        json!({}),
    );
    assert_eq!(ask(ClientKind::Deluge, quiet).await, (NOT_TOLD, Vec::new()));
}

#[tokio::test]
async fn utorrent() {
    let row = json!([
        HASH, 201, "Game", 10, 500, 5, 2, 250, 700, 100, 60, "", 5, 40, 3, 120, 65536, 1, 5
    ]);
    let answers = vec![
        (
            "token.html",
            json!("<html><div id='token'>TOKEN</div></html>"),
        ),
        ("list=1", json!({ "torrents": [row] })),
        (
            "getprops",
            json!({ "props": [{ "hash": HASH, "trackers":
                format!("{}\r\n\r\nudp://down.org:1337/{PASSKEY}\r\n", announce()) }] }),
        ),
    ];
    let trackers = vec![
        tracker("https://tracker.org", None, None),
        tracker("udp://down.org:1337", None, None),
    ];
    assert_eq!(ask(ClientKind::UTorrent, answers).await, (TOLD, trackers));
}

#[test]
fn links_are_reduced_to_their_site() {
    assert_eq!(
        site("https://user:pass@t.org:8443/k/announce"),
        "https://t.org:8443"
    );
    assert_eq!(site("udp://[2001:db8::1]:80/x"), "udp://[2001:db8::1]:80");
    assert_eq!(site("https://"), "https://…");
    assert_eq!(site("secret"), "…");
    let error = format!(
        "error for url ({}): refused, see http://a.org/{PASSKEY}",
        announce()
    );
    assert_eq!(
        redact_links(&error),
        "error for url (https://tracker.org): refused, see http://a.org"
    );
    assert_eq!(redact_links("é://x timed out"), "é://… timed out");
    assert_eq!(redact_links("no link"), "no link");
}
