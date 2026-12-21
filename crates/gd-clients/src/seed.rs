//! Cross-seed: a torrent of another tracker added over files already on the disk, without
//! ever downloading. It is added paused, checked by the client, and started only when every
//! piece is there; otherwise it is removed, without its files.

use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::error::{ClientError, ClientResult};
use crate::{TorrentClient, TorrentStatus};

/// Category or label of the cross-seeds (qBittorrent, Transmission 4, Deluge with Label).
pub const SEED_CATEGORY: &str = "gamedweller-cross-seed";

/// A `.torrent` to share from files already there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedRequest {
    pub file: Vec<u8>,
    pub file_name: String,
    /// Info hash, lower case hexadecimal.
    pub hash: String,
    /// Folder of the files as the client sees it: that of the source torrent, or that of
    /// the hard links.
    pub save_path: String,
    /// The tracker it comes from.
    pub tag: String,
}

/// How long the check of a torrent just added is watched.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace {
    pub poll: Duration,
    /// A check not seen by then is over.
    pub start: Duration,
    /// Longest check waited for.
    pub limit: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(2),
            start: Duration::from_secs(60),
            limit: Duration::from_secs(3 * 3600),
        }
    }
}

/// What each client does for a cross-seed.
#[async_trait]
pub(crate) trait SeedSteps: TorrentClient {
    /// Adds the torrent paused in the folder of its files.
    async fn add_paused(&self, request: &SeedRequest) -> ClientResult<()>;
    async fn recheck(&self, hash: &str) -> ClientResult<()>;
    /// The state reported by the client says its files are being checked.
    fn is_checking(&self, raw_state: &str) -> bool;
    fn pace(&self) -> Pace {
        Pace::default()
    }
}

/// Adds, checks and starts a cross-seed. A torrent already in the client is never touched:
/// no addition, and above all no removal.
pub(crate) async fn run(client: &dyn SeedSteps, request: &SeedRequest) -> ClientResult<()> {
    let hashes = [request.hash.clone()];
    if !client.statuses(&hashes).await?.is_empty() {
        return Err(ClientError::AlreadyThere);
    }
    client.add_paused(request).await?;
    let checked = async {
        client.recheck(&request.hash).await?;
        if wait_check(client, &hashes).await?.progress < 1.0 {
            return Err(ClientError::Incomplete);
        }
        client.start(&request.hash).await
    }
    .await;
    if checked.is_err()
        && let Err(error) = client.remove(&request.hash, false).await
    {
        // never with its files
        tracing::warn!(%error, "cannot remove an abandoned cross-seed");
    }
    checked
}

/// Waits for the end of the check: complete, or checked, or never seen checking.
async fn wait_check(client: &dyn SeedSteps, hashes: &[String]) -> ClientResult<TorrentStatus> {
    let pace = client.pace();
    let begin = Instant::now();
    let mut seen = false;
    loop {
        let status = client.statuses(hashes).await?.into_iter().next();
        let waited = begin.elapsed();
        match status {
            _ if waited > pace.limit => return Err(ClientError::Incomplete),
            Some(status) if client.is_checking(&status.raw_state) => seen = true,
            Some(status) if status.progress >= 1.0 || seen || waited > pace.start => {
                return Ok(status);
            }
            None if waited > pace.start => return Err(ClientError::Incomplete),
            _ => {}
        }
        tokio::time::sleep(pace.poll).await;
    }
}

#[cfg(test)]
mod tests;
