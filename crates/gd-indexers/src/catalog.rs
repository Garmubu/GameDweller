//! Catalog of indexer definitions, downloaded from the server of the Prowlarr project (the
//! same source as Prowlarr itself) and cached on disk, plus the user's own definitions.
//!
//! - list: kept 6 hours in memory, copied to `definitions/list.json` (used when the server
//!   does not answer);
//! - definitions: each YAML file kept 24 hours in `definitions/<id>.yml`; read order: custom
//!   definition, fresh cache, server, stale cache;
//! - custom definitions: `definitions/custom/*.yml`, added to the list and replacing an
//!   official definition with the same id;
//! - games index: whether each site lists games, computed in the background from the
//!   definitions (the list does not give the categories), in `definitions/games-index.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::cardigann::definition::{Definition, SettingsField, parse_definition};
use crate::error::{IndexerError, IndexerResult};

pub const DEFINITIONS_SERVER: &str = "https://indexers.prowlarr.com";
pub const DEFINITIONS_BRANCH: &str = "master";
pub const DEFINITIONS_VERSION: u32 = 12;

const LIST_TTL: Duration = Duration::from_secs(6 * 3600);
const DEFINITION_TTL: Duration = Duration::from_secs(24 * 3600);
/// Entries of the games index are checked again after this time.
const INDEX_TTL_SECS: i64 = 30 * 24 * 3600;
const MAX_ANSWER: usize = 64 * 1024 * 1024;
/// Definitions read at the same time while building the games index.
const INDEX_CONCURRENCY: usize = 4;
/// A definition that could not be read for the games index is tried again after this.
const INDEX_RETRY: Duration = Duration::from_secs(30 * 60);

/// A definition of the catalog (`CardigannMetaDefinition`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// `public`, `semi-private` or `private`.
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub links: Vec<String>,
    /// From `definitions/custom`.
    #[serde(default)]
    pub custom: bool,
    /// Whether the site lists games; `None` until the games index knows it.
    #[serde(default)]
    pub games: Option<bool>,
}

/// The catalog as shown to the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub definitions: Vec<Meta>,
    pub custom_dir: String,
    /// When the list was last downloaded, Unix epoch milliseconds.
    pub fetched_at: Option<i64>,
    /// Set when the server could not be reached and a copy is shown (or nothing).
    pub warning: Option<String>,
    /// Definitions whose categories are known, out of the total.
    pub games_indexed: usize,
    /// Whether the categories are being read in the background.
    pub indexing: bool,
}

/// A definition prepared for the settings form.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefinitionInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub language: String,
    pub links: Vec<String>,
    pub settings: Vec<SettingsField>,
    pub login: String,
    pub captcha: bool,
    pub games: bool,
    pub custom: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct IndexEntry {
    games: bool,
    checked_at: i64,
}

#[derive(Default)]
struct Memory {
    list: Option<(Instant, Vec<Meta>)>,
    index: Option<HashMap<String, IndexEntry>>,
    indexing: bool,
    /// Definitions that could not be read, and when: not asked again before
    /// [`INDEX_RETRY`].
    failed: HashMap<String, Instant>,
}

/// Downloads and caches definitions.
#[derive(Clone)]
pub struct Repository {
    dir: PathBuf,
    server: String,
    client: reqwest::Client,
    memory: Arc<Mutex<Memory>>,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// Identifiers are file names: refuse anything that could leave the folder.
pub fn valid_id(id: &str) -> bool {
    !id.trim().is_empty()
        && id.len() <= 100
        && !id.contains(['/', '\\', '.', ':'])
        && !id.chars().any(char::is_control)
}

fn modified_age(path: &Path) -> Option<Duration> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

impl Repository {
    /// Repository caching into `data_dir/definitions`.
    pub fn new(data_dir: &Path) -> IndexerResult<Self> {
        Self::with_server(data_dir, DEFINITIONS_SERVER)
    }

    /// Repository using another definition server (tests).
    pub fn with_server(data_dir: &Path, server: &str) -> IndexerResult<Self> {
        let dir = data_dir.join("definitions");
        let _ = std::fs::create_dir_all(dir.join("custom"));
        // redirections must stay on HTTPS (the test server itself may be plain HTTP)
        let client = reqwest::Client::builder()
            .user_agent(concat!("GameDweller/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .gzip(true)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.url().scheme() != "https" {
                    attempt.error("redirection outside HTTPS refused")
                } else if attempt.previous().len() > 5 {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(|e| IndexerError::Network(e.to_string()))?;
        Ok(Self {
            dir,
            server: server.trim_end_matches('/').to_owned(),
            client,
            memory: Arc::new(Mutex::new(Memory::default())),
        })
    }

    /// Folder of the user's own definitions.
    pub fn custom_dir(&self) -> PathBuf {
        self.dir.join("custom")
    }

    fn base_url(&self) -> String {
        format!("{}/{DEFINITIONS_BRANCH}/{DEFINITIONS_VERSION}", self.server)
    }

    async fn fetch(&self, url: &str) -> IndexerResult<Vec<u8>> {
        let response = self.client.get(url).send().await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(IndexerError::DefinitionNotFound(String::new()));
        }
        if !response.status().is_success() {
            return Err(IndexerError::Status(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_ANSWER as u64)
        {
            return Err(IndexerError::Parse("the answer is too large".into()));
        }
        let bytes = response.bytes().await?;
        if bytes.len() > MAX_ANSWER {
            return Err(IndexerError::Parse("the answer is too large".into()));
        }
        Ok(bytes.to_vec())
    }

    /// The user's own definitions (unreadable files are skipped).
    fn custom_definitions(&self) -> Vec<Definition> {
        let Ok(entries) = std::fs::read_dir(self.custom_dir()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case("yml"))
            {
                continue;
            }
            match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| parse_definition(&text))
            {
                Ok(definition) if valid_id(&definition.id) => out.push(definition),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    file = %path.display(),
                    "custom definition ignored: {error}"
                ),
            }
        }
        out
    }

    fn with_custom(&self, mut list: Vec<Meta>) -> Vec<Meta> {
        for definition in self.custom_definitions() {
            let meta = Meta {
                id: definition.id.clone(),
                name: definition.name.clone(),
                description: definition.description.clone(),
                kind: definition.kind.clone(),
                language: definition.language.clone(),
                links: definition.links.clone(),
                custom: true,
                games: Some(definition.has_games()),
            };
            match list.iter_mut().find(|m| m.id == meta.id) {
                Some(existing) => *existing = meta,
                None => list.push(meta),
            }
        }
        list
    }

    async fn load_index(&self, memory: &mut Memory) -> HashMap<String, IndexEntry> {
        if let Some(index) = &memory.index {
            return index.clone();
        }
        let index: HashMap<String, IndexEntry> = tokio::fs::read(self.dir.join("games-index.json"))
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        memory.index = Some(index.clone());
        index
    }

    /// Lists the definitions: from memory (6 hours), the server, or the copy on disk.
    pub async fn list(&self) -> IndexerResult<Listing> {
        let mut memory = self.memory.lock().await;
        let mut warning = None;
        let list = match &memory.list {
            Some((at, list)) if at.elapsed() < LIST_TTL => list.clone(),
            _ => {
                let cache = self.dir.join("list.json");
                let downloaded = match self.fetch(&self.base_url()).await {
                    Ok(bytes) => match serde_json::from_slice::<Vec<Meta>>(&bytes) {
                        Ok(list) => {
                            let _ = tokio::fs::write(&cache, &bytes).await;
                            Ok(list)
                        }
                        Err(error) => Err(IndexerError::Parse(error.to_string())),
                    },
                    Err(error) => Err(error),
                };
                let list = match downloaded {
                    Ok(list) => list,
                    Err(error) => {
                        let cached = tokio::fs::read(&cache)
                            .await
                            .ok()
                            .and_then(|bytes| serde_json::from_slice::<Vec<Meta>>(&bytes).ok());
                        match cached {
                            Some(list) => {
                                warning = Some(format!(
                                    "the list of indexers could not be updated ({error}); the saved copy is shown"
                                ));
                                list
                            }
                            None => {
                                let custom = self.with_custom(Vec::new());
                                if custom.is_empty() {
                                    return Err(IndexerError::DefinitionsUnavailable(
                                        error.to_string(),
                                    ));
                                }
                                warning =
                                    Some(format!("the list of indexers is unavailable ({error})"));
                                custom
                            }
                        }
                    }
                };
                let list: Vec<Meta> = list.into_iter().filter(|m| valid_id(&m.id)).collect();
                if warning.is_none() {
                    memory.list = Some((Instant::now(), list.clone()));
                }
                list
            }
        };
        let index = self.load_index(&mut memory).await;
        let mut list = self.with_custom(list);
        let mut indexed = 0;
        for meta in &mut list {
            if meta.games.is_none()
                && let Some(entry) = index.get(&meta.id)
            {
                meta.games = Some(entry.games);
            }
            if meta.games.is_some() {
                indexed += 1;
            }
        }
        list.sort_by_key(|m| m.name.to_lowercase());
        let fetched_at = std::fs::metadata(self.dir.join("list.json"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        Ok(Listing {
            definitions: list,
            custom_dir: self.custom_dir().display().to_string(),
            fetched_at,
            warning,
            games_indexed: indexed,
            indexing: memory.indexing,
        })
    }

    /// Forgets the list in memory: the next listing asks the server again.
    pub async fn refresh(&self) {
        self.memory.lock().await.list = None;
    }

    async fn read_definition(&self, path: &Path) -> Option<Definition> {
        let text = tokio::fs::read_to_string(path).await.ok()?;
        parse_definition(&text).ok()
    }

    /// A definition: custom file, fresh cache, server, stale cache.
    pub async fn get(&self, id: &str) -> IndexerResult<Definition> {
        if !valid_id(id) {
            return Err(IndexerError::Invalid(format!(
                "invalid definition id {id:?}"
            )));
        }
        if let Some(definition) = self.custom_definitions().into_iter().find(|d| d.id == id) {
            return Ok(definition);
        }
        let cache = self.dir.join(format!("{id}.yml"));
        if modified_age(&cache).is_some_and(|age| age < DEFINITION_TTL)
            && let Some(definition) = self.read_definition(&cache).await
        {
            return Ok(definition);
        }
        match self.fetch(&format!("{}/{id}", self.base_url())).await {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let definition = parse_definition(&text)
                    .map_err(|e| IndexerError::InvalidDefinition(format!("{id}: {e}")))?;
                let _ = tokio::fs::write(&cache, &bytes).await;
                Ok(definition)
            }
            Err(error) => {
                if let Some(definition) = self.read_definition(&cache).await {
                    return Ok(definition);
                }
                Err(match error {
                    IndexerError::DefinitionNotFound(_) => {
                        IndexerError::DefinitionNotFound(id.to_owned())
                    }
                    other => other,
                })
            }
        }
    }

    /// Settings form of a definition.
    pub async fn info(&self, id: &str) -> IndexerResult<DefinitionInfo> {
        let definition = self.get(id).await?;
        let custom = self.custom_definitions().iter().any(|d| d.id == id);
        Ok(DefinitionInfo {
            id: definition.id.clone(),
            name: definition.name.clone(),
            description: definition.description.clone(),
            kind: definition.kind.clone(),
            language: definition.language.clone(),
            links: definition.links.clone(),
            settings: definition.settings.clone(),
            login: definition
                .login
                .as_ref()
                .map(|l| l.method.clone())
                .unwrap_or_default(),
            captcha: definition
                .login
                .as_ref()
                .is_some_and(|l| l.captcha.is_some()),
            games: definition.has_games(),
            custom,
        })
    }

    /// Fills the games index in the background, a few definitions at a time. Returns at
    /// once when the index is complete or already being built.
    pub async fn build_games_index(&self) {
        let pending: Vec<String> = {
            let mut memory = self.memory.lock().await;
            if memory.indexing {
                return;
            }
            let pending = self.pending(&mut memory).await;
            if pending.is_empty() {
                return;
            }
            memory.indexing = true;
            pending
        };
        tracing::info!(
            count = pending.len(),
            "reading the categories of the indexer definitions"
        );
        let mut results = futures::stream::iter(pending)
            .map(|id| async move {
                let games = self.get(&id).await.ok().map(|d| d.has_games());
                (id, games)
            })
            .buffer_unordered(INDEX_CONCURRENCY);
        let mut done = 0usize;
        while let Some((id, games)) = results.next().await {
            let mut memory = self.memory.lock().await;
            let Some(games) = games else {
                memory.failed.insert(id, Instant::now());
                continue;
            };
            let mut index = self.load_index(&mut memory).await;
            index.insert(
                id,
                IndexEntry {
                    games,
                    checked_at: now_secs(),
                },
            );
            memory.index = Some(index.clone());
            done += 1;
            if done.is_multiple_of(25)
                && let Ok(json) = serde_json::to_vec(&index)
            {
                let _ = tokio::fs::write(self.dir.join("games-index.json"), json).await;
            }
        }
        let mut memory = self.memory.lock().await;
        if let Some(index) = &memory.index
            && let Ok(json) = serde_json::to_vec(index)
        {
            let _ = tokio::fs::write(self.dir.join("games-index.json"), json).await;
        }
        memory.indexing = false;
    }

    /// Whether the games index is being built.
    pub async fn indexing(&self) -> bool {
        self.memory.lock().await.indexing
    }

    /// Whether some definitions of the list in memory still have to be read for the games
    /// index (definitions that failed recently are not counted).
    pub async fn needs_indexing(&self) -> bool {
        let mut memory = self.memory.lock().await;
        !memory.indexing && !self.pending(&mut memory).await.is_empty()
    }

    /// Definitions of the list in memory missing from the games index or too old, except
    /// those that failed less than [`INDEX_RETRY`] ago.
    async fn pending(&self, memory: &mut Memory) -> Vec<String> {
        let Some((_, list)) = memory.list.clone() else {
            return Vec::new();
        };
        let index = self.load_index(memory).await;
        let now = now_secs();
        list.iter()
            .filter(|m| {
                index
                    .get(&m.id)
                    .is_none_or(|e| now - e.checked_at > INDEX_TTL_SECS)
            })
            .filter(|m| {
                memory
                    .failed
                    .get(&m.id)
                    .is_none_or(|at| at.elapsed() > INDEX_RETRY)
            })
            .map(|m| m.id.clone())
            .collect()
    }

    /// Type of a definition (public, semi-private, private): custom file or cache whatever
    /// its age, else the server. Empty when unknown.
    pub async fn kind(&self, id: &str) -> String {
        if !valid_id(id) {
            return String::new();
        }
        if let Some(definition) = self.custom_definitions().into_iter().find(|d| d.id == id) {
            return definition.kind;
        }
        if let Some(definition) = self
            .read_definition(&self.dir.join(format!("{id}.yml")))
            .await
        {
            return definition.kind;
        }
        self.get(id).await.map(|d| d.kind).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const DEFINITION: &str = "id: gamesite\nname: Game Site\ntype: public\nlanguage: en-US\nlinks:\n  - https://games.example/\ncaps:\n  categorymappings:\n    - {id: 1, cat: PC/Games}\nsearch:\n  paths:\n    - path: s\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n";

    /// Minimal HTTP server answering the list and one definition; `up` switches it off.
    async fn server(up: Arc<AtomicBool>, hits: Arc<AtomicUsize>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let up = Arc::clone(&up);
                let hits = Arc::clone(&hits);
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..n]).to_string();
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    hits.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = if !up.load(Ordering::SeqCst) {
                        ("503 Service Unavailable", String::new())
                    } else if path == "/master/12" {
                        (
                            "200 OK",
                            r#"[{"id":"gamesite","name":"Game Site","type":"public","language":"en-US","links":["https://games.example/"]},{"id":"../evil","name":"Evil"},{"id":"broken","name":"Zz Broken","type":"public"}]"#.to_owned(),
                        )
                    } else if path == "/master/12/gamesite" {
                        ("200 OK", DEFINITION.to_owned())
                    } else {
                        ("404 Not Found", String::new())
                    };
                    let answer = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
        format!("http://{address}")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gd-catalog-{name}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn list_cache_custom_and_index() {
        let up = Arc::new(AtomicBool::new(true));
        let hits = Arc::new(AtomicUsize::new(0));
        let url = server(Arc::clone(&up), Arc::clone(&hits)).await;
        let dir = temp_dir("list");
        let repository = Repository::with_server(&dir, &url).unwrap();

        let listing = repository.list().await.unwrap();
        assert!(listing.warning.is_none());
        // the invalid id is dropped
        assert_eq!(listing.definitions.len(), 2);
        assert_eq!(listing.definitions[0].games, None);
        assert!(!listing.indexing);
        assert!(repository.needs_indexing().await);

        repository.build_games_index().await;
        let listing = repository.list().await.unwrap();
        assert_eq!(listing.definitions[0].games, Some(true));
        // the definition that cannot be read stays unknown and is not asked again at once
        assert_eq!(listing.definitions[1].games, None);
        assert_eq!(listing.games_indexed, 1);
        assert!(!repository.needs_indexing().await);
        assert!(dir.join("definitions/games-index.json").exists());

        // the server goes down: the saved copies are used
        up.store(false, Ordering::SeqCst);
        let offline = Repository::with_server(&dir, &url).unwrap();
        let listing = offline.list().await.unwrap();
        assert!(listing.warning.is_some());
        assert_eq!(listing.definitions.len(), 2);
        let definition = offline.get("gamesite").await.unwrap();
        assert_eq!(definition.name, "Game Site");

        // a custom definition with the same id replaces the official one
        std::fs::write(
            dir.join("definitions/custom/mine.yml"),
            DEFINITION.replace("name: Game Site", "name: My Site"),
        )
        .unwrap();
        let listing = offline.list().await.unwrap();
        assert_eq!(listing.definitions[0].name, "My Site");
        assert!(listing.definitions[0].custom);
        assert_eq!(offline.get("gamesite").await.unwrap().name, "My Site");

        assert!(matches!(
            offline.get("../evil").await,
            Err(IndexerError::Invalid(_))
        ));
        assert!(!valid_id("a.b") && !valid_id("a/b") && !valid_id("") && valid_id("1337x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn no_server_and_no_copy_is_an_error() {
        let up = Arc::new(AtomicBool::new(false));
        let url = server(up, Arc::new(AtomicUsize::new(0))).await;
        let dir = temp_dir("none");
        let repository = Repository::with_server(&dir, &url).unwrap();
        assert!(matches!(
            repository.list().await,
            Err(IndexerError::DefinitionsUnavailable(_))
        ));
        assert!(repository.get("gamesite").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
