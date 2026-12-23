//! Added by GameDweller: what each tracker of a running torrent last answered.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Weak};

use librqbit_core::hash_id::Id20;
use parking_lot::Mutex;
use url::Url;

/// What a tracker said of a torrent since it was started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackerReport {
    /// It answered at least once.
    pub answered: bool,
    /// Peers it announces: those that have the whole torrent, and the others.
    pub seeders: Option<u64>,
    pub leechers: Option<u64>,
    /// Why the last announce failed. It may hold the address of the tracker.
    pub error: Option<String>,
}

type ByTracker = Mutex<BTreeMap<Url, TrackerReport>>;

/// The torrents being announced, by peer id (a session) and info hash. The entry of a
/// torrent lives as long as its announces.
static RUNNING: LazyLock<Mutex<HashMap<(Id20, Id20), Weak<ByTracker>>>> =
    LazyLock::new(Mutex::default);

/// The reports of the trackers of a torrent, none when it is not being announced.
pub fn tracker_reports(peer_id: Id20, info_hash: Id20) -> Vec<(Url, TrackerReport)> {
    let reports = RUNNING
        .lock()
        .get(&(peer_id, info_hash))
        .and_then(Weak::upgrade);
    reports.map_or_else(Vec::new, |reports| {
        reports
            .lock()
            .iter()
            .map(|(url, report)| (url.clone(), report.clone()))
            .collect()
    })
}

/// Where the announces of a torrent are reported.
pub(crate) struct Reports(Arc<ByTracker>);

impl Reports {
    pub(crate) fn new<'a>(
        peer_id: Id20,
        info_hash: Id20,
        trackers: impl Iterator<Item = &'a Url>,
    ) -> Self {
        let reports = Arc::new(Mutex::new(
            trackers
                .map(|url| (url.clone(), TrackerReport::default()))
                .collect(),
        ));
        let mut running = RUNNING.lock();
        running.retain(|_, reports| reports.strong_count() > 0);
        running.insert((peer_id, info_hash), Arc::downgrade(&reports));
        Self(reports)
    }

    pub(crate) fn answered(&self, url: &Url, seeders: Option<u64>, leechers: Option<u64>) {
        self.0.lock().insert(
            url.clone(),
            TrackerReport {
                answered: true,
                seeders,
                leechers,
                error: None,
            },
        );
    }

    /// The counts of the last answer are kept.
    pub(crate) fn failed(&self, url: &Url, error: &anyhow::Error) {
        self.0.lock().entry(url.clone()).or_default().error = Some(format!("{error:#}"));
    }
}
