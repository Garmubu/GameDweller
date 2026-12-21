//! Cross-seed: after the installation of a game, its release is looked for on the trackers
//! the user ticked, and shared from the files already downloaded, without ever downloading.
//! While the option is off nothing here runs: no search, no file, no change in the torrent
//! client. Only the cross-seeds added before keep following their download until it goes.
//! The comparison and the records are in `gd_core::crossseed`. Ported from cinearr.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gd_clients::{SeedRequest, TorrentClient, TorrentStatus, TransferState, join_remote};
use gd_common::files::clean_file_name;
use gd_common::sync::lock;
use gd_common::time::civil_from_days;
use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::crossseed::{self, CrossSeed, Limiter, REQUEST_SPACING, SharedFile};
use gd_core::download_clients::DownloadClient;
use gd_core::downloads::{self, Download, state as download_state};
use gd_core::indexers::{self, Indexer};
use gd_core::releases;
use gd_core::settings::{AfterInstall, map_local_path};
use gd_core::time::now_ms;
use gd_indexers::download::TorrentPayload;
use gd_indexers::search::{self, SearchTarget};
use gd_security::file_rules::check_files;
use gd_security::torrent_meta::parse_torrent;
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::indexing;
use crate::state::AppState;

/// Time between two looks at the cross-seeds.
const FOLLOW_EVERY: Duration = Duration::from_secs(5);
/// Time between two catch-ups of the past downloads.
const BACKFILL_EVERY: Duration = Duration::from_secs(600);
/// A torrent missing from the client this many looks in a row (a minute) is gone.
const GONE_AFTER: u32 = 12;
const SEARCH_TIMEOUT: Duration = Duration::from_secs(25);
/// Folder of the hard links, in the download folder.
const LINKS_FOLDER: &str = "cross-seed";

/// A download to look for on the trackers.
#[derive(Debug, Clone, Copy)]
struct Job {
    download_id: i64,
    /// Asked with the button of the game: searched even if searched lately.
    manual: bool,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    running: bool,
}

/// State of the cross-seed while GameDweller runs.
#[derive(Default)]
pub struct CrossSeeding {
    queue: Mutex<Queue>,
    limiter: Mutex<Limiter>,
    /// Looks in a row without a torrent in its client.
    missing: Mutex<HashMap<String, u32>>,
    /// Searches the user is waiting for: they go first.
    user_searches: AtomicUsize,
}

impl CrossSeeding {
    /// To hold while the user waits for a search.
    pub fn user_search(&self) -> UserSearch<'_> {
        self.user_searches.fetch_add(1, Ordering::SeqCst);
        UserSearch(&self.user_searches)
    }
}

pub struct UserSearch<'a>(&'a AtomicUsize);

impl Drop for UserSearch<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn problem(code: &str, message: &str) -> CommandError {
    CommandError::new(code, message)
}

fn disabled() -> CommandError {
    problem("crossseed.disabled", "Cross-seed is turned off.")
}

/// A completed download that can be shared.
struct Source {
    download: Download,
    hash: String,
    client_row: DownloadClient,
    client: Arc<dyn TorrentClient>,
    status: TorrentStatus,
    files: Vec<SharedFile>,
    /// Indexer the download comes from, not searched.
    origin: Option<i64>,
}

/// Why a download cannot be shared, or what is needed to share it.
async fn source_of(state: &AppState, download_id: i64) -> CommandResult<Source> {
    let settings = state.settings.read().await.clone();
    if settings.after_install != AfterInstall::Keep {
        return Err(problem(
            "crossseed.after_install",
            "Cross-seed needs the torrent to be kept after the installation.",
        ));
    }
    let download = downloads::get(&state.db, download_id).await?;
    let nothing = || {
        problem(
            "crossseed.nothing",
            "No completed download of this game is in the torrent client.",
        )
    };
    if download.state != download_state::COMPLETED {
        return Err(nothing());
    }
    if !download.excluded_files.is_empty() {
        return Err(problem(
            "crossseed.excluded",
            "Files were left out of this download: it cannot be shared on other trackers.",
        ));
    }
    if download.protection.is_some() || download.password_note.is_some() {
        return Err(problem(
            "crossseed.protected",
            "A password-protected release is not shared on other trackers.",
        ));
    }
    if crate::installation::check(state, download_id).await?.risky {
        return Err(problem(
            "crossseed.malicious",
            "Malicious behaviour was reported: this download is not shared.",
        ));
    }
    let hash = download.client_hash.clone().ok_or_else(nothing)?;
    let (client_row, client) = state.client_of(&download).await?;
    if !client.can_seed() {
        return Err(problem(
            "crossseed.client",
            "This torrent client cannot share the files of another torrent.",
        ));
    }
    let status = client
        .statuses(std::slice::from_ref(&hash))
        .await?
        .into_iter()
        .next()
        .filter(|status| status.progress >= 1.0)
        .ok_or_else(nothing)?;
    let files: Vec<SharedFile> = client
        .files(&hash)
        .await?
        .into_iter()
        .map(|file| SharedFile {
            path: file.name,
            size: file.size,
        })
        .collect();
    if files.is_empty() {
        return Err(nothing());
    }
    let origin = releases::get(&state.db, download.release_id)
        .await?
        .indexer_id;
    Ok(Source {
        download,
        hash,
        client_row,
        client,
        status,
        files,
        origin,
    })
}

/// The indexers ticked in the settings and still enabled.
async fn targets(state: &AppState) -> CommandResult<Vec<Indexer>> {
    let ticked = state.settings.read().await.cross_seed.indexers.clone();
    Ok(indexers::list_enabled(&state.db)
        .await?
        .into_iter()
        .filter(|indexer| ticked.contains(&indexer.id))
        .collect())
}

async fn enabled(state: &AppState) -> bool {
    state.settings.read().await.cross_seed.enabled
}

fn enqueue(app: &AppHandle, job: Job) {
    let state = app.state::<AppState>();
    let mut queue = lock(&state.cross_seeding.queue);
    if !job.manual && queue.jobs.iter().any(|j| j.download_id == job.download_id) {
        return;
    }
    queue.jobs.push_back(job);
    if !std::mem::replace(&mut queue.running, true) {
        tauri::async_runtime::spawn(run_queue(app.clone()));
    }
}

/// Searches the downloads of the queue one after the other.
async fn run_queue(app: AppHandle) {
    let state = app.state::<AppState>();
    loop {
        let job = {
            let mut queue = lock(&state.cross_seeding.queue);
            let job = queue.jobs.pop_front();
            queue.running = job.is_some();
            job
        };
        let Some(job) = job else {
            return;
        };
        if let Err(error) = search_job(&app, &state, job).await {
            tracing::info!(download_id = job.download_id, code = %error.code, "no cross-seed");
        }
    }
}

/// After the installation of a game: looks for its release on the other trackers.
pub async fn after_install(app: &AppHandle, download_id: i64) {
    if enabled(&app.state::<AppState>()).await {
        enqueue(
            app,
            Job {
                download_id,
                manual: false,
            },
        );
    }
}

/// The button of the game: searches its completed downloads again. Returns how many.
pub async fn search_game(app: &AppHandle, game_id: i64) -> CommandResult<usize> {
    let state = app.state::<AppState>();
    if !enabled(&state).await {
        return Err(disabled());
    }
    if targets(&state).await?.is_empty() {
        return Err(problem(
            "crossseed.no_indexers",
            "No indexer is ticked for cross-seed (Settings → Torrent client).",
        ));
    }
    let mut queued = 0;
    let mut refusal = None;
    for download in downloads::list_for_game(&state.db, game_id).await? {
        match source_of(&state, download.id).await {
            Ok(_) => {
                enqueue(
                    app,
                    Job {
                        download_id: download.id,
                        manual: true,
                    },
                );
                queued += 1;
            }
            Err(error) => refusal = Some(error),
        }
    }
    match refusal {
        Some(error) if queued == 0 => Err(error),
        None if queued == 0 => Err(problem(
            "crossseed.nothing",
            "No completed download of this game is in the torrent client.",
        )),
        _ => Ok(queued),
    }
}

/// Waits for the turn of the next request to an indexer, after the searches of the user.
async fn wait_turn(state: &AppState, indexer_id: i64) {
    while state.cross_seeding.user_searches.load(Ordering::SeqCst) > 0 {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let wait = lock(&state.cross_seeding.limiter).book(indexer_id, Instant::now(), REQUEST_SPACING);
    tokio::time::sleep(wait).await;
}

/// Searches one download on every ticked indexer except the one it comes from, and adds at
/// most one cross-seed per indexer.
async fn search_job(app: &AppHandle, state: &AppState, job: Job) -> CommandResult<()> {
    if !enabled(state).await {
        return Ok(());
    }
    let source = source_of(state, job.download_id).await?;
    let size = crossseed::shared_size(&source.files);
    let queries = search::search_queries(&source.download.game_title);
    for indexer in targets(state).await? {
        if Some(indexer.id) == source.origin {
            continue;
        }
        let shared = crossseed::list(&state.db).await?.iter().any(|seed| {
            seed.download_id == source.download.id && seed.indexer_id == Some(indexer.id)
        });
        if shared
            || (!job.manual
                && crossseed::searched_recently(&state.db, &source.hash, indexer.id).await?)
        {
            continue;
        }
        // turned off meanwhile
        if !enabled(state).await {
            return Ok(());
        }
        let target = match indexing::search_target(state, &indexer).await {
            Ok(target) => target,
            Err(error) => {
                tracing::debug!(indexer = %indexer.name, code = %error.code, "not searched");
                continue;
            }
        };
        let found = search_indexer(state, &target, &queries).await;
        crossseed::mark_searched(&state.db, &source.hash, indexer.id).await?;
        for item in found {
            // the .torrent is only fetched for a size equal to the byte
            let same_hash = item
                .info_hash
                .as_deref()
                .is_some_and(|hash| hash.eq_ignore_ascii_case(&source.hash));
            if item.size != Some(size) || same_hash {
                continue;
            }
            let Some(link) = item.link.as_deref() else {
                continue;
            };
            wait_turn(state, indexer.id).await;
            if try_release(app, state, &source, &indexer, &item.title, link).await {
                break;
            }
        }
    }
    Ok(())
}

/// The releases of one indexer for the game, trying the next wording when nothing is found.
async fn search_indexer(
    state: &AppState,
    target: &SearchTarget,
    queries: &[Vec<String>],
) -> Vec<gd_indexers::torznab::TorznabItem> {
    for group in queries {
        wait_turn(state, target.indexer_id).await;
        let (found, _) = search::search_all(
            &state.http,
            std::slice::from_ref(target),
            std::slice::from_ref(group),
            SEARCH_TIMEOUT,
            &state.backoff,
        )
        .await;
        if !found.is_empty() {
            return found.into_iter().map(|found| found.item).collect();
        }
    }
    Vec::new()
}

/// Whether the names of a torrent can be written as they are.
fn safe_names(files: &[SharedFile]) -> bool {
    files.iter().all(|file| {
        file.path
            .split('/')
            .all(|segment| clean_file_name(segment) == segment)
    })
}

fn joined(folder: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(folder.to_path_buf(), |path, part| path.join(part))
}

/// Makes the hard links that give the files of `from` the names of a candidate. Nothing is
/// overwritten, and nothing is ever copied.
fn make_links(dir: &Path, from: &Path, pairs: &[(String, String)]) -> Result<Vec<PathBuf>, String> {
    let mut made = Vec::with_capacity(pairs.len());
    let outcome = pairs.iter().try_for_each(|(name, original)| {
        let link = joined(dir, name);
        if std::fs::symlink_metadata(&link).is_ok() {
            return Err(format!("already there: {}", link.display()));
        }
        if let Some(folder) = link.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        // on another disk, or a file system without hard links: the release is left
        std::fs::hard_link(joined(from, original), &link).map_err(|e| e.to_string())?;
        made.push(link);
        Ok(())
    });
    match outcome {
        Ok(()) => Ok(made),
        Err(error) => {
            remove_links(dir, &made);
            Err(error)
        }
    }
}

/// Removes the hard links of a cross-seed, then the folders left empty: never another file.
fn remove_links(dir: &Path, links: &[PathBuf]) {
    for link in links.iter().filter(|link| link.starts_with(dir)) {
        if std::fs::symlink_metadata(link).is_ok_and(|metadata| metadata.is_file())
            && let Err(error) = std::fs::remove_file(link)
        {
            tracing::warn!(path = %link.display(), %error, "a hard link was not removed");
        }
    }
    remove_empty_folders(dir);
    if let Some(parent) = dir
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == LINKS_FOLDER))
    {
        std::fs::remove_dir(parent).ok();
    }
}

/// `remove_dir` leaves a folder that holds something.
fn remove_empty_folders(folder: &Path) {
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_empty_folders(&entry.path());
            }
        }
    }
    std::fs::remove_dir(folder).ok();
}

/// Tries one release: its `.torrent` is fetched, checked like any download, compared with
/// the files and, when it matches, added over them.
async fn try_release(
    app: &AppHandle,
    state: &AppState,
    source: &Source,
    indexer: &Indexer,
    title: &str,
    link: &str,
) -> bool {
    let bytes = match indexing::fetch_release(state, Some(indexer), link).await {
        Ok(TorrentPayload::File { bytes, .. }) => bytes,
        Ok(TorrentPayload::Magnet(_)) => return false,
        Err(error) => {
            tracing::debug!(indexer = %indexer.name, code = %error.code, "no .torrent file");
            return false;
        }
    };
    let Ok(meta) = parse_torrent(&bytes) else {
        return false;
    };
    if !check_files(&meta.files).excluded.is_empty() {
        tracing::debug!(indexer = %indexer.name, "a release with refused files is left");
        return false;
    }
    let hash = meta.info_hash.to_ascii_lowercase();
    let known = crossseed::list(&state.db)
        .await
        .is_ok_and(|seeds| seeds.iter().any(|seed| seed.info_hash == hash));
    if known || hash.eq_ignore_ascii_case(&source.hash) {
        return false;
    }
    let candidate: Vec<SharedFile> = meta
        .files
        .iter()
        .map(|file| SharedFile {
            path: file.path.clone(),
            size: file.size,
        })
        .collect();
    let matched = match crossseed::compare(&source.files, &candidate) {
        Ok(matched) => matched,
        Err(reason) => {
            tracing::debug!(indexer = %indexer.name, %reason, "not the same files");
            return false;
        }
    };

    let mut save_path = source.status.save_path.clone();
    let mut link_dir = None;
    let mut links = Vec::new();
    if matched.renamed() {
        if !safe_names(&candidate) {
            return false;
        }
        // the names the torrent expects, as hard links beside the files
        let mappings = state.settings.read().await.path_mappings.clone();
        let local = PathBuf::from(map_local_path(&save_path, &mappings));
        let folder = clean_file_name(&indexer.name);
        let dir = local.join(LINKS_FOLDER).join(&folder);
        let pairs = crossseed::links(&source.files, &candidate);
        match make_links(&dir, &local, &pairs) {
            Ok(made) => links = made,
            Err(error) => {
                tracing::info!(indexer = %indexer.name, %error, "no hard links: release left");
                return false;
            }
        }
        link_dir = Some(dir);
        save_path = join_remote(&join_remote(&save_path, LINKS_FOLDER), &folder);
    }
    let request = SeedRequest {
        file: bytes,
        file_name: format!("{}.torrent", clean_file_name(title)),
        hash: hash.clone(),
        save_path,
        tag: indexer.name.replace(',', " "),
    };
    if let Err(error) = source.client.seed_existing(&request).await {
        if let Some(dir) = &link_dir {
            remove_links(dir, &links);
        }
        match error {
            gd_clients::ClientError::Incomplete => {
                record(state, &source.download, &indexer.name, "abandoned").await;
            }
            gd_clients::ClientError::AlreadyThere => {}
            error => tracing::warn!(indexer = %indexer.name, %error, "cross-seed not added"),
        }
        return false;
    }
    let seed = CrossSeed {
        info_hash: hash,
        source_hash: source.hash.clone(),
        download_id: source.download.id,
        game_id: source.download.game_id,
        client_id: source.client_row.id,
        indexer_id: Some(indexer.id),
        indexer_name: indexer.name.clone(),
        name: title.to_owned(),
        link_dir: link_dir.map(|dir| dir.display().to_string()),
        links: serde_json::to_string(&links).unwrap_or_else(|_| "[]".into()),
        added_at: now_ms(),
    };
    if let Err(error) = crossseed::insert(&state.db, &seed).await {
        tracing::warn!(%error, "the cross-seed could not be recorded");
    }
    record(state, &source.download, &indexer.name, "added").await;
    let _ = app.emit(events::DOWNLOADS_CHANGED, ());
    true
}

async fn record(state: &AppState, download: &Download, indexer: &str, action: &str) {
    let level = match action {
        "added" => ActivityLevel::Success,
        "abandoned" => ActivityLevel::Warning,
        _ => ActivityLevel::Info,
    };
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::CrossSeed,
            format!("Cross-seed {action} on {indexer}: {}", download.game_title),
        )
        .game(download.game_id)
        .level(level)
        .data(json!({
            "title": download.game_title,
            "indexer": indexer,
            "action": action,
        })),
    )
    .await;
}

/// Removes one cross-seed: from its client (never with the files), its hard links, its
/// record. The record stays when the client did not answer, to try again.
async fn drop_seed(state: &AppState, seed: &CrossSeed, action: &str) -> CommandResult<()> {
    let removed = match state.client_by_id(seed.client_id).await {
        Ok((_, client)) => client
            .remove(&seed.info_hash, false)
            .await
            .map_err(CommandError::from),
        Err(error) => Err(error),
    };
    // the links go even when the client is away: the files must be free to be deleted
    if let Some(dir) = &seed.link_dir {
        let links: Vec<PathBuf> = seed.link_paths().into_iter().map(PathBuf::from).collect();
        remove_links(Path::new(dir), &links);
    }
    removed?;
    crossseed::delete(&state.db, &seed.info_hash).await?;
    lock(&state.cross_seeding.missing).remove(&seed.info_hash);
    if let Ok(download) = downloads::get(&state.db, seed.download_id).await {
        record(state, &download, &seed.indexer_name, action).await;
    }
    Ok(())
}

/// Removes the cross-seeds of a download, before the download itself goes.
pub async fn remove_for_download(state: &AppState, download_id: i64) {
    let seeds = crossseed::list(&state.db).await.unwrap_or_default();
    for seed in seeds.iter().filter(|seed| seed.download_id == download_id) {
        if let Err(error) = drop_seed(state, seed, "removed").await {
            tracing::warn!(code = %error.code, "a cross-seed is left in the torrent client");
        }
    }
}

/// Removes one cross-seed, asked by the user.
pub async fn remove(state: &AppState, info_hash: &str) -> CommandResult<()> {
    let seed = crossseed::list(&state.db)
        .await?
        .into_iter()
        .find(|seed| seed.info_hash == info_hash);
    match seed {
        Some(seed) => drop_seed(state, &seed, "removed").await,
        None => Ok(()),
    }
}

/// Removes every cross-seed (the option turned off). Returns how many went.
pub async fn remove_all(state: &AppState) -> CommandResult<usize> {
    let mut removed = 0;
    let mut failed = None;
    for seed in crossseed::list(&state.db).await? {
        match drop_seed(state, &seed, "removed").await {
            Ok(()) => removed += 1,
            Err(error) => failed = Some(error),
        }
    }
    failed.map_or(Ok(removed), Err)
}

/// A torrent missing from its client for about a minute is gone.
fn gone(state: &AppState, hash: &str, present: bool) -> bool {
    let mut missing = lock(&state.cross_seeding.missing);
    if present {
        missing.remove(hash);
        return false;
    }
    let count = missing.entry(hash.to_owned()).or_default();
    *count += 1;
    *count >= GONE_AFTER
}

/// Removes the cross-seeds whose download went, whose files no longer check, and those the
/// user removed from the client. Without cross-seeds, the client is asked nothing.
async fn follow(app: &AppHandle, state: &AppState) -> CommandResult<()> {
    for seed in crossseed::list(&state.db).await? {
        let download = downloads::get(&state.db, seed.download_id).await;
        let Ok((_, client)) = state.client_by_id(seed.client_id).await else {
            continue;
        };
        let hashes = [seed.info_hash.clone(), seed.source_hash.clone()];
        let Ok(statuses) = client.statuses(&hashes).await else {
            continue;
        };
        let find = |hash: &str| {
            statuses
                .iter()
                .find(|status| status.hash.eq_ignore_ascii_case(hash))
        };
        let (own, source) = (find(&seed.info_hash), find(&seed.source_hash));
        let source_gone = gone(state, &seed.source_hash, source.is_some());
        let own_gone = gone(state, &seed.info_hash, own.is_some());
        let action = if own_gone || source_gone || download.is_err() {
            Some("removed")
        } else {
            // its files no longer check: they are never completed from the peers
            own.filter(|status| {
                status.progress < 1.0
                    && matches!(
                        status.state,
                        TransferState::Downloading
                            | TransferState::Stalled
                            | TransferState::Paused
                            | TransferState::Error
                    )
            })
            .map(|_| "abandoned")
        };
        if let Some(action) = action {
            if let Err(error) = drop_seed(state, &seed, action).await {
                tracing::debug!(code = %error.code, "a cross-seed could not be removed yet");
            }
            let _ = app.emit(events::DOWNLOADS_CHANGED, ());
        }
    }
    Ok(())
}

/// Queues the past downloads never searched, the most recent first, a few a day.
async fn backfill(app: &AppHandle, state: &AppState) -> CommandResult<()> {
    let settings = state.settings.read().await.cross_seed.clone();
    if !settings.enabled || !settings.backfill || lock(&state.cross_seeding.queue).running {
        return Ok(());
    }
    let targets = targets(state).await?;
    let mut past: Vec<Download> = downloads::list(&state.db)
        .await?
        .into_iter()
        .filter(|download| download.installed && download.state == download_state::COMPLETED)
        .collect();
    past.sort_by_key(|download| std::cmp::Reverse(download.completed_at));
    let mut todo = Vec::new();
    for download in past {
        let Some(hash) = &download.client_hash else {
            continue;
        };
        for indexer in &targets {
            if !crossseed::searched_recently(&state.db, hash, indexer.id).await? {
                // a download that cannot be shared does not use the count of the day
                if source_of(state, download.id).await.is_ok() {
                    todo.push(download.id);
                }
                break;
            }
        }
    }
    let (year, month, day) = civil_from_days(now_ms() / 86_400_000);
    let today = format!("{year:04}-{month:02}-{day:02}");
    let taken = crossseed::take_backfill(&state.db, &today, todo.len()).await?;
    for download_id in todo.into_iter().take(taken) {
        enqueue(
            app,
            Job {
                download_id,
                manual: false,
            },
        );
    }
    Ok(())
}

/// A cross-seed, for the page of its game.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossSeedView {
    #[serde(flatten)]
    pub seed: CrossSeed,
    /// `seeding`, `stopped`, `checking` or `missing`.
    pub state: &'static str,
    pub ratio: Option<f64>,
}

/// What the page of a game shows about cross-seed.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameCrossSeed {
    /// The option is on and the game has a completed download: it can be searched.
    pub available: bool,
    /// Code of the reason why none of its downloads can be shared.
    pub problem: Option<String>,
    pub seeds: Vec<CrossSeedView>,
}

pub async fn of_game(state: &AppState, game_id: i64) -> CommandResult<GameCrossSeed> {
    let mut shown = GameCrossSeed::default();
    for seed in crossseed::list(&state.db).await? {
        if seed.game_id != game_id {
            continue;
        }
        let status = match state.client_by_id(seed.client_id).await {
            Ok((_, client)) => client
                .statuses(std::slice::from_ref(&seed.info_hash))
                .await
                .ok()
                .and_then(|statuses| statuses.into_iter().next()),
            Err(_) => None,
        };
        let state_name = match &status {
            None => "missing",
            Some(status) if status.state == TransferState::Checking => "checking",
            Some(status) if status.stopped => "stopped",
            Some(_) => "seeding",
        };
        shown.seeds.push(CrossSeedView {
            ratio: status.and_then(|status| status.ratio),
            state: state_name,
            seed,
        });
    }
    if !enabled(state).await {
        return Ok(shown);
    }
    let completed: Vec<Download> = downloads::list_for_game(&state.db, game_id)
        .await?
        .into_iter()
        .filter(|download| download.state == download_state::COMPLETED)
        .collect();
    shown.available = !completed.is_empty();
    for download in completed {
        match source_of(state, download.id).await {
            Ok(_) => {
                shown.problem = None;
                break;
            }
            Err(error) => shown.problem = Some(error.code),
        }
    }
    Ok(shown)
}

/// Follows the cross-seeds, and catches up the past downloads when asked to.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut caught_up = Instant::now();
        loop {
            tokio::time::sleep(FOLLOW_EVERY).await;
            if let Err(error) = follow(&app, &state).await {
                tracing::warn!(code = %error.code, "the cross-seeds could not be followed");
            }
            if caught_up.elapsed() >= BACKFILL_EVERY {
                caught_up = Instant::now();
                if let Err(error) = backfill(&app, &state).await {
                    tracing::warn!(code = %error.code, "no catch-up of the past downloads");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_links_are_made_and_removed_without_touching_the_files() {
        let root = std::env::temp_dir().join(format!("gd-links-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("Game/Docs")).unwrap();
        std::fs::write(root.join("Game/Docs/a.txt"), b"data").unwrap();
        let dir = root.join(LINKS_FOLDER).join("Tracker");
        let pairs = vec![(
            "Game 1.0/Docs/a.txt".to_owned(),
            "Game/Docs/a.txt".to_owned(),
        )];
        let links = make_links(&dir, &root, &pairs).unwrap();
        assert_eq!(std::fs::read(&links[0]).unwrap(), b"data");
        // nothing is overwritten
        assert!(make_links(&dir, &root, &pairs).is_err());
        assert!(links[0].exists());
        remove_links(&dir, &links);
        assert!(!root.join(LINKS_FOLDER).exists());
        assert_eq!(
            std::fs::read(root.join("Game/Docs/a.txt")).unwrap(),
            b"data"
        );
        // a missing file leaves nothing behind
        let missing = vec![
            pairs[0].clone(),
            ("Game 1.0/b".to_owned(), "Game/b".to_owned()),
        ];
        assert!(make_links(&dir, &root, &missing).is_err());
        assert!(!root.join(LINKS_FOLDER).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unsafe_names_are_refused() {
        let file = |path: &str| SharedFile {
            path: path.into(),
            size: 1,
        };
        assert!(safe_names(&[file("Game/setup.exe")]));
        assert!(!safe_names(&[file("Game/../setup.exe")]));
        assert!(!safe_names(&[file("Game/d:e")]));
        assert!(!safe_names(&[file("Game//a")]));
    }
}
