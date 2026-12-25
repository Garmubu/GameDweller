//! Metadata service: combines the sources, the local cache and the library.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gd_core::Database;
use gd_core::games::{self, Game, NewGame, ReleaseState};
use gd_core::metadata_cache;
use gd_core::secrets::{SharedSecretStore, names};
use gd_core::time::now_ms;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::app_types::{self, AppType};
use crate::companies;
use crate::error::{MetadataError, MetadataResult};
use crate::http;
use crate::igdb::{IgdbClient, IgdbCredentials, IgdbGame};
use crate::models::{
    DlcInfo, FeaturedResponse, Fetched, GameDetails, GameSource, GameSummary, MetadataLanguage,
    SearchResponse, SourceState,
};
use crate::steam::{self, Company, SteamClient};
use crate::text::comparable_title;

const SEARCH_TTL: Duration = Duration::from_secs(60 * 60);
const DETAILS_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const FEATURED_TTL: Duration = Duration::from_secs(30 * 60);
const IGDB_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The kind of an application does not change.
const TYPE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// An application unknown to the store is asked again the next day.
const UNKNOWN_TYPE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

fn type_key(appid: i64) -> String {
    format!("steam:type:{appid}")
}

/// Keeps the games: Steam applications whose kind is a game (see [`app_types::is_game`]) and
/// IGDB entries whose name is not a soundtrack or hardware.
pub fn retain_games(items: &mut Vec<GameSummary>, kinds: &HashMap<i64, Option<AppType>>) {
    items.retain(|item| match item.source {
        GameSource::Steam => app_types::is_game(
            item.source_id,
            &item.title,
            kinds.get(&item.source_id).copied().flatten(),
        ),
        GameSource::Igdb => !app_types::is_non_game_name(&item.title),
    });
}
/// Maximum number of DLCs read for a game.
pub const MAX_DLC: usize = 200;

fn dlcs_key(appid: i64, language: MetadataLanguage) -> String {
    format!("steam:dlcs:{}:{appid}", language.code())
}

/// Games of the publishers and studios found by a source.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CompanyGames<T> {
    companies: Vec<String>,
    games: Vec<T>,
}

/// An IGDB game, with its Steam application when IGDB knows it, as kept in the cache.
type CachedIgdbGame = (Option<i64>, GameDetails);

fn cached_igdb_games(games: Vec<IgdbGame>) -> Vec<CachedIgdbGame> {
    games
        .into_iter()
        .map(|game| (game.steam_appid, game.details))
        .collect()
}

/// A search needs two characters.
fn too_short(term: &str) -> bool {
    term.chars().count() < 2
}

/// Answer to a search that was not made.
fn no_search() -> SearchResponse {
    SearchResponse {
        items: Vec::new(),
        companies: Vec::new(),
        steam: SourceState::Ok,
        igdb: SourceState::Disabled,
        stale: false,
    }
}

pub struct MetadataService {
    db: Database,
    secrets: SharedSecretStore,
    http: reqwest::Client,
    steam: SteamClient,
    igdb: RwLock<Option<Option<Arc<IgdbClient>>>>,
}

fn ttl_ms(ttl: Duration) -> i64 {
    i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX)
}

impl MetadataService {
    pub fn new(db: Database, secrets: SharedSecretStore) -> MetadataResult<Self> {
        let http = http::client()?;
        Ok(Self {
            db,
            secrets,
            steam: SteamClient::new(http.clone()),
            http,
            igdb: RwLock::new(None),
        })
    }

    /// Returns the value cached under `key` if it is fresh, otherwise fetches it. When the
    /// source fails, an expired cache entry is returned and flagged as stale.
    async fn cached<T, F, Fut>(
        &self,
        key: &str,
        source: &str,
        ttl: Duration,
        fetch: F,
    ) -> MetadataResult<Fetched<T>>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce() -> Fut,
        Fut: Future<Output = MetadataResult<T>>,
    {
        let entry = metadata_cache::get(&self.db, key).await?;
        if let Some(entry) = &entry
            && entry.is_fresh(now_ms())
            && let Ok(value) = serde_json::from_str::<T>(&entry.content)
        {
            return Ok(Fetched {
                value,
                stale: false,
            });
        }
        match fetch().await {
            Ok(value) => {
                let content = serde_json::to_string(&value)?;
                metadata_cache::put(&self.db, key, source, &content, ttl_ms(ttl)).await?;
                Ok(Fetched {
                    value,
                    stale: false,
                })
            }
            Err(error) => {
                if let Some(entry) = entry
                    && let Ok(value) = serde_json::from_str::<T>(&entry.content)
                {
                    tracing::warn!(%key, %error, "source unavailable, serving cached data");
                    return Ok(Fetched { value, stale: true });
                }
                Err(error)
            }
        }
    }

    // ----- Kinds of applications -----

    /// Kind of each Steam application: from the cache, otherwise from the store by batches.
    /// `None` when the store does not describe the application or cannot be reached.
    pub async fn app_types(&self, appids: &[i64]) -> HashMap<i64, Option<AppType>> {
        self.app_types_with(
            appids,
            |batch| async move { self.steam.app_types(&batch).await },
        )
        .await
    }

    async fn app_types_with<F, Fut>(
        &self,
        appids: &[i64],
        fetch: F,
    ) -> HashMap<i64, Option<AppType>>
    where
        F: Fn(Vec<i64>) -> Fut,
        Fut: Future<Output = MetadataResult<HashMap<i64, AppType>>>,
    {
        let mut unique = Vec::new();
        for &appid in appids {
            if !unique.contains(&appid) {
                unique.push(appid);
            }
        }
        let keys: Vec<String> = unique.iter().copied().map(type_key).collect();
        let cached = metadata_cache::get_many(&self.db, &keys)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "cannot read the cached application kinds");
                HashMap::new()
            });
        let now = now_ms();
        let mut kinds = HashMap::with_capacity(unique.len());
        let mut missing = Vec::new();
        for appid in unique {
            let known = cached
                .get(&type_key(appid))
                .filter(|entry| entry.is_fresh(now))
                .and_then(|entry| serde_json::from_str::<Option<AppType>>(&entry.content).ok());
            match known {
                Some(kind) => {
                    kinds.insert(appid, kind);
                }
                None => missing.push(appid),
            }
        }
        for batch in missing.chunks(steam::ITEMS_BATCH) {
            match fetch(batch.to_vec()).await {
                Ok(found) => {
                    for &appid in batch {
                        let kind = found.get(&appid).copied();
                        self.remember_type(appid, kind).await;
                        kinds.insert(appid, kind);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "cannot get the kind of the applications");
                    for &appid in batch {
                        kinds.insert(appid, None);
                    }
                }
            }
        }
        kinds
    }

    async fn remember_type(&self, appid: i64, kind: Option<AppType>) {
        let ttl = if kind.is_some() {
            TYPE_TTL
        } else {
            UNKNOWN_TYPE_TTL
        };
        let Ok(content) = serde_json::to_string(&kind) else {
            return;
        };
        if let Err(error) =
            metadata_cache::put(&self.db, &type_key(appid), "steam", &content, ttl_ms(ttl)).await
        {
            tracing::warn!(%error, appid, "cannot cache the kind of an application");
        }
    }

    /// Removes what is not a game from `items`.
    async fn keep_games(&self, items: &mut Vec<GameSummary>) {
        let appids: Vec<i64> = items
            .iter()
            .filter(|item| item.source == GameSource::Steam)
            .map(|item| item.source_id)
            .collect();
        let kinds = self.app_types(&appids).await;
        retain_games(items, &kinds);
    }

    // ----- IGDB configuration -----

    /// IGDB client built from the stored credentials, if any.
    async fn igdb_client(&self) -> Option<Arc<IgdbClient>> {
        if let Some(client) = self.igdb.read().await.as_ref() {
            return client.clone();
        }
        let client = match self.stored_credentials() {
            Ok(Some(credentials)) => {
                Some(Arc::new(IgdbClient::new(self.http.clone(), credentials)))
            }
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(%error, "cannot read IGDB credentials");
                None
            }
        };
        *self.igdb.write().await = Some(client.clone());
        client
    }

    fn stored_credentials(&self) -> MetadataResult<Option<IgdbCredentials>> {
        let id = self.secrets.get(names::IGDB_CLIENT_ID)?;
        let secret = self.secrets.get(names::IGDB_CLIENT_SECRET)?;
        Ok(match (id, secret) {
            (Some(client_id), Some(client_secret))
                if !client_id.is_empty() && !client_secret.is_empty() =>
            {
                Some(IgdbCredentials {
                    client_id,
                    client_secret,
                })
            }
            _ => None,
        })
    }

    /// Whether IGDB credentials are stored.
    pub async fn igdb_configured(&self) -> bool {
        self.igdb_client().await.is_some()
    }

    /// Tests credentials without storing them.
    pub async fn test_igdb(&self, credentials: IgdbCredentials) -> MetadataResult<()> {
        IgdbClient::new(self.http.clone(), credentials).test().await
    }

    /// Stores IGDB credentials in the Windows Credential Manager.
    pub async fn save_igdb(&self, credentials: IgdbCredentials) -> MetadataResult<()> {
        self.secrets
            .set(names::IGDB_CLIENT_ID, credentials.client_id.trim())?;
        self.secrets
            .set(names::IGDB_CLIENT_SECRET, credentials.client_secret.trim())?;
        *self.igdb.write().await = None;
        metadata_cache::clear_source(&self.db, "igdb").await?;
        Ok(())
    }

    /// Removes the IGDB credentials.
    pub async fn clear_igdb(&self) -> MetadataResult<()> {
        self.secrets.delete(names::IGDB_CLIENT_ID)?;
        self.secrets.delete(names::IGDB_CLIENT_SECRET)?;
        *self.igdb.write().await = None;
        metadata_cache::clear_source(&self.db, "igdb").await?;
        Ok(())
    }

    // ----- Queries -----

    /// Searches games on Steam and, when configured, on IGDB (games missing from Steam).
    pub async fn search(
        &self,
        term: &str,
        language: MetadataLanguage,
    ) -> MetadataResult<SearchResponse> {
        let term = term.trim();
        if too_short(term) {
            return Ok(no_search());
        }
        let normalized = term.to_lowercase();
        let steam_key = format!("steam:search:{}:{normalized}", language.code());
        let steam_future = self.cached(&steam_key, "steam", SEARCH_TTL, || {
            self.steam.search(term, language)
        });
        let igdb_future = async {
            match self.igdb_client().await {
                None => None,
                Some(client) => {
                    let key = format!("igdb:search:{normalized}");
                    Some(
                        self.cached(&key, "igdb", SEARCH_TTL, || async move {
                            Ok(cached_igdb_games(client.search(term).await?))
                        })
                        .await,
                    )
                }
            }
        };
        let (steam_result, igdb_result) = tokio::join!(steam_future, igdb_future);
        self.answer(steam_result, igdb_result).await
    }

    /// Lists the games of the publishers and studios whose name answers `term`, from Steam
    /// and, when configured, from IGDB (games missing from Steam).
    pub async fn search_company(
        &self,
        term: &str,
        language: MetadataLanguage,
    ) -> MetadataResult<SearchResponse> {
        let term = term.trim();
        if too_short(term) {
            return Ok(no_search());
        }
        let normalized = term.to_lowercase();
        let key = format!("steam:company:{}:{normalized}", language.code());
        let steam = self
            .cached(&key, "steam", SEARCH_TTL, || {
                self.steam_company(term, language)
            })
            .await;
        let mut names = steam
            .as_ref()
            .map(|fetched| fetched.value.companies.clone())
            .unwrap_or_default();
        // Asked second: Steam gives the full names ("EA" is "Electronic Arts").
        let igdb = match self.igdb_client().await {
            None => None,
            Some(client) => {
                let key = format!("igdb:company:{normalized}");
                let known = names.clone();
                Some(
                    self.cached(&key, "igdb", SEARCH_TTL, || async move {
                        let (companies, games) = client.company_games(term, &known).await?;
                        Ok(CompanyGames {
                            companies,
                            games: cached_igdb_games(games),
                        })
                    })
                    .await,
                )
            }
        };
        if let Some(Ok(fetched)) = &igdb
            && !fetched.value.games.is_empty()
        {
            names.extend(fetched.value.companies.iter().cloned());
        }
        let answer = self
            .answer(
                steam.map(|fetched| fetched.map(|found| found.games)),
                igdb.map(|result| result.map(|fetched| fetched.map(|found| found.games))),
            )
            .await?;
        Ok(SearchResponse {
            companies: companies::distinct(names),
            ..answer
        })
    }

    /// Games of the publishers and studios that Steam finds for `term`.
    async fn steam_company(
        &self,
        term: &str,
        language: MetadataLanguage,
    ) -> MetadataResult<CompanyGames<GameSummary>> {
        let mut found = self.steam.companies(term).await?;
        if found.is_empty() {
            // the exact name may still have been typed
            found.push(Company {
                name: term.to_owned(),
                publisher: true,
                developer: true,
            });
        }
        let mut companies = Vec::new();
        let mut games: Vec<GameSummary> = Vec::new();
        let mut seen = HashSet::new();
        for company in found {
            let listed = self.steam.company_games(&company, language).await?;
            if !listed.is_empty() {
                companies.push(company.name);
            }
            games.extend(
                listed
                    .into_iter()
                    .filter(|game| seen.insert(game.source_id)),
            );
        }
        for batch in games.chunks_mut(steam::ITEMS_BATCH) {
            match self.steam.complete(batch).await {
                Ok(kinds) => {
                    for (appid, kind) in kinds {
                        self.remember_type(appid, Some(kind)).await;
                    }
                }
                // the games keep the usual addresses of their pictures
                Err(error) => tracing::warn!(%error, "cannot get the pictures of the games"),
            }
        }
        Ok(CompanyGames { companies, games })
    }

    /// Answer to a search: the games of Steam, then the ones that only IGDB knows.
    async fn answer(
        &self,
        steam_result: MetadataResult<Fetched<Vec<GameSummary>>>,
        igdb_result: Option<MetadataResult<Fetched<Vec<CachedIgdbGame>>>>,
    ) -> MetadataResult<SearchResponse> {
        let mut stale = false;
        let mut items = Vec::new();
        let steam_state = match steam_result {
            Ok(fetched) => {
                stale |= fetched.stale;
                items = fetched.value;
                SourceState::Ok
            }
            Err(error) => SourceState::Error(error.to_string()),
        };

        let igdb_state = match igdb_result {
            None => SourceState::Disabled,
            Some(Err(error)) => SourceState::Error(error.to_string()),
            Some(Ok(fetched)) => {
                stale |= fetched.stale;
                let steam_ids: HashSet<i64> = items.iter().map(|item| item.source_id).collect();
                let steam_titles: HashSet<String> = items
                    .iter()
                    .map(|item| comparable_title(&item.title))
                    .collect();
                for (steam_appid, details) in fetched.value {
                    let known_on_steam = steam_appid.is_some_and(|id| steam_ids.contains(&id))
                        || steam_titles.contains(&comparable_title(&details.title));
                    if !known_on_steam {
                        items.push(
                            IgdbGame {
                                details,
                                steam_appid,
                            }
                            .summary(),
                        );
                    }
                }
                SourceState::Ok
            }
        };

        if items.is_empty()
            && let SourceState::Error(message) = &steam_state
        {
            tracing::warn!(%message, "game search failed");
        }

        self.keep_games(&mut items).await;
        self.mark_library(&mut items).await?;
        Ok(SearchResponse {
            items,
            companies: Vec::new(),
            steam: steam_state,
            igdb: igdb_state,
            stale,
        })
    }

    /// Highlights of the Discover page: games only, sections left empty are removed.
    pub async fn featured(&self, language: MetadataLanguage) -> MetadataResult<FeaturedResponse> {
        // `v2`: the entries of version 0.1 still hold the promotions.
        let key = format!("steam:featured:v2:{}", language.code());
        let fetched = self
            .cached(&key, "steam", FEATURED_TTL, || {
                self.steam.featured(language)
            })
            .await?;
        let mut sections = fetched.value;
        let appids: Vec<i64> = sections
            .iter()
            .flat_map(|section| section.items.iter().map(|item| item.source_id))
            .collect();
        let kinds = self.app_types(&appids).await;
        for section in &mut sections {
            retain_games(&mut section.items, &kinds);
            self.mark_library(&mut section.items).await?;
        }
        sections.retain(|section| !section.items.is_empty());
        Ok(FeaturedResponse {
            sections,
            stale: fetched.stale,
        })
    }

    /// Details of a game from its source.
    pub async fn details(
        &self,
        source: GameSource,
        id: i64,
        language: MetadataLanguage,
    ) -> MetadataResult<GameDetails> {
        let mut details = match source {
            GameSource::Steam => {
                // `v2`: the entries of version 0.1 do not say whether the product is a game.
                let key = format!("steam:details:v2:{}:{id}", language.code());
                let details = self
                    .cached(&key, "steam", DETAILS_TTL, || {
                        self.steam.details(id, language)
                    })
                    .await?
                    .value;
                if details.app_type.is_some() {
                    self.remember_type(id, details.app_type).await;
                }
                details
            }
            GameSource::Igdb => {
                let client = self
                    .igdb_client()
                    .await
                    .ok_or(MetadataError::NotConfigured)?;
                let key = format!("igdb:game:{id}");
                self.cached(&key, "igdb", IGDB_TTL, || async move {
                    let game = client.game(id).await?;
                    Ok::<GameDetails, MetadataError>(game.details)
                })
                .await?
                .value
            }
        };
        let index = games::index(&self.db).await?;
        details.library_id = match source {
            GameSource::Steam => index.by_steam_appid.get(&id).copied(),
            GameSource::Igdb => index.by_igdb_id.get(&id).copied(),
        };
        Ok(details)
    }

    /// The DLCs of a Steam game, the first [`MAX_DLC`] ones.
    pub async fn dlcs(
        &self,
        appid: i64,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<DlcInfo>> {
        let details = self.details(GameSource::Steam, appid, language).await?;
        let dlcs = self
            .cached(&dlcs_key(appid, language), "steam", DETAILS_TTL, || async {
                let mut dlcs = Vec::new();
                let appids = &details.dlc_appids[..details.dlc_appids.len().min(MAX_DLC)];
                for batch in appids.chunks(steam::ITEMS_BATCH) {
                    dlcs.extend(self.steam.dlcs(batch, language).await?);
                }
                Ok(dlcs)
            })
            .await?;
        Ok(dlcs.value)
    }

    /// The DLCs of a Steam game with their English names, when they were already read. The
    /// store is not asked.
    pub async fn known_dlcs(&self, appid: i64) -> Vec<DlcInfo> {
        metadata_cache::get(&self.db, &dlcs_key(appid, MetadataLanguage::English))
            .await
            .ok()
            .flatten()
            .and_then(|entry| serde_json::from_str(&entry.content).ok())
            .unwrap_or_default()
    }

    // ----- Games waiting for their release -----

    /// Rereads the release of the games added before their release. Returns the games that
    /// are now released (their state becomes [`ReleaseState::Released`]).
    pub async fn check_releases(&self, language: MetadataLanguage) -> MetadataResult<Vec<Game>> {
        self.check_releases_with(|game| async move { self.release_info(&game, language).await })
            .await
    }

    async fn check_releases_with<F, Fut>(&self, fetch: F) -> MetadataResult<Vec<Game>>
    where
        F: Fn(Game) -> Fut,
        Fut: Future<Output = MetadataResult<Option<NewGame>>>,
    {
        let mut released = Vec::new();
        for game in games::list_upcoming(&self.db).await? {
            let id = game.id;
            match fetch(game).await {
                Ok(Some(fresh)) => {
                    let updated = games::update_metadata(&self.db, id, &fresh).await?;
                    if updated.release_state == Some(ReleaseState::Released) {
                        released.push(updated);
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, game = id, "cannot check the release"),
            }
        }
        Ok(released)
    }

    /// Current data of a game from its source, bypassing the cache.
    async fn release_info(
        &self,
        game: &Game,
        language: MetadataLanguage,
    ) -> MetadataResult<Option<NewGame>> {
        if let Some(appid) = game.steam_appid {
            let details = self.steam.details(appid, language).await?;
            let key = format!("steam:details:v2:{}:{appid}", language.code());
            if let Ok(content) = serde_json::to_string(&details)
                && let Err(error) =
                    metadata_cache::put(&self.db, &key, "steam", &content, ttl_ms(DETAILS_TTL))
                        .await
            {
                tracing::debug!(%error, "cannot cache the details");
            }
            return Ok(Some(details.to_new_game()));
        }
        if let Some(id) = game.igdb_id
            && let Some(client) = self.igdb_client().await
        {
            return Ok(Some(client.game(id).await?.details.to_new_game()));
        }
        Ok(None)
    }

    /// Fills `library_id` for games already in the library.
    async fn mark_library(&self, items: &mut [GameSummary]) -> MetadataResult<()> {
        let index = games::index(&self.db).await?;
        for item in items {
            item.library_id = match item.source {
                GameSource::Steam => index.by_steam_appid.get(&item.source_id).copied(),
                GameSource::Igdb => index.by_igdb_id.get(&item.source_id).copied(),
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gd_core::secrets::MemoryStore;

    async fn service() -> MetadataService {
        let db = Database::in_memory().await.unwrap();
        MetadataService::new(db, Arc::new(MemoryStore::default())).unwrap()
    }

    #[tokio::test]
    async fn cached_value_is_served_without_fetching() {
        let service = service().await;
        let first = service
            .cached("k", "test", SEARCH_TTL, || async { Ok(vec![1, 2, 3]) })
            .await
            .unwrap();
        assert_eq!(first.value, [1, 2, 3]);
        let second: Fetched<Vec<i32>> = service
            .cached("k", "test", SEARCH_TTL, || async {
                Err(MetadataError::Network("must not be called".into()))
            })
            .await
            .unwrap();
        assert_eq!(second.value, [1, 2, 3]);
        assert!(!second.stale);
    }

    #[tokio::test]
    async fn expired_value_is_served_when_the_source_fails() {
        let service = service().await;
        metadata_cache::put(&service.db, "k", "test", "[4]", -1)
            .await
            .unwrap();
        let fetched: Fetched<Vec<i32>> = service
            .cached("k", "test", SEARCH_TTL, || async {
                Err(MetadataError::Network("offline".into()))
            })
            .await
            .unwrap();
        assert_eq!(fetched.value, [4]);
        assert!(fetched.stale);
    }

    #[tokio::test]
    async fn dlcs_already_read_need_no_request() {
        let service = service().await;
        assert!(service.known_dlcs(1245620).await.is_empty());
        let dlc = DlcInfo {
            appid: 2778580,
            title: "ELDEN RING Shadow of the Erdtree".into(),
            release_date: None,
            header: None,
            extra: false,
        };
        let content = serde_json::to_string(&[&dlc]).unwrap();
        // expired: still good enough to recognise the releases
        metadata_cache::put(
            &service.db,
            &dlcs_key(1245620, MetadataLanguage::English),
            "steam",
            &content,
            -1,
        )
        .await
        .unwrap();
        assert_eq!(service.known_dlcs(1245620).await, [dlc]);
    }

    #[tokio::test]
    async fn errors_without_cache_are_returned() {
        let service = service().await;
        let result: MetadataResult<Fetched<Vec<i32>>> = service
            .cached("missing", "test", SEARCH_TTL, || async {
                Err(MetadataError::RateLimited)
            })
            .await;
        assert!(matches!(result, Err(MetadataError::RateLimited)));
    }

    #[tokio::test]
    async fn igdb_configuration_round_trip() {
        let service = service().await;
        assert!(!service.igdb_configured().await);
        service
            .save_igdb(IgdbCredentials {
                client_id: " id ".into(),
                client_secret: "secret".into(),
            })
            .await
            .unwrap();
        assert!(service.igdb_configured().await);
        assert_eq!(
            service
                .secrets
                .get(names::IGDB_CLIENT_ID)
                .unwrap()
                .as_deref(),
            Some("id")
        );
        service.clear_igdb().await.unwrap();
        assert!(!service.igdb_configured().await);
    }

    #[tokio::test]
    async fn short_searches_return_nothing() {
        let service = service().await;
        let response = service
            .search(" a ", MetadataLanguage::French)
            .await
            .unwrap();
        assert!(response.items.is_empty());
    }

    fn summary(appid: i64, title: &str) -> GameSummary {
        GameSummary {
            source: GameSource::Steam,
            source_id: appid,
            title: title.into(),
            cover: None,
            cover_fallback: None,
            landscape: None,
            release_date: None,
            library_id: None,
        }
    }

    #[tokio::test]
    async fn games_of_a_company_come_from_both_sources_once() {
        let service = service().await;
        for appid in [1, 2, 3] {
            let kind = if appid == 3 {
                AppType::Software
            } else {
                AppType::Game
            };
            service.remember_type(appid, Some(kind)).await;
        }
        let added = games::insert(
            &service.db,
            &NewGame {
                steam_appid: Some(2),
                title: "Sekiro".into(),
                ..NewGame::default()
            },
        )
        .await
        .unwrap();
        let steam = Fetched {
            value: vec![
                summary(1, "ELDEN RING"),
                summary(2, "Sekiro"),
                summary(3, "Editor"),
            ],
            stale: false,
        };
        let igdb = |id, title: &str, steam_appid| {
            let details = GameDetails {
                source: GameSource::Igdb,
                source_id: id,
                steam_appid: None,
                igdb_id: Some(id),
                title: title.into(),
                description: None,
                release_date: None,
                release_date_label: None,
                coming_soon: false,
                genres: Vec::new(),
                developers: Vec::new(),
                publishers: Vec::new(),
                images: Default::default(),
                dlc_appids: Vec::new(),
                library_id: None,
                app_type: None,
                is_game: true,
            };
            (steam_appid, details)
        };
        let igdb = Fetched {
            value: vec![
                igdb(10, "Elden Ring", None),
                igdb(11, "Shadows Die Twice", Some(2)),
                igdb(12, "Ninja Blade", None),
            ],
            stale: true,
        };
        let answer = service.answer(Ok(steam), Some(Ok(igdb))).await.unwrap();
        let found: Vec<_> = answer
            .items
            .iter()
            .map(|item| (item.title.as_str(), item.library_id))
            .collect();
        assert_eq!(
            found,
            [
                ("ELDEN RING", None),
                ("Sekiro", Some(added.id)),
                ("Ninja Blade", None)
            ]
        );
        assert!(answer.stale);
    }

    #[tokio::test]
    async fn a_company_already_searched_needs_no_request() {
        let service = service().await;
        service.remember_type(1, Some(AppType::Game)).await;
        let found = CompanyGames {
            companies: vec!["FromSoftware, Inc.".into(), "FromSoftware".into()],
            games: vec![summary(1, "ELDEN RING")],
        };
        metadata_cache::put(
            &service.db,
            "steam:company:fr:from software",
            "steam",
            &serde_json::to_string(&found).unwrap(),
            ttl_ms(SEARCH_TTL),
        )
        .await
        .unwrap();
        let answer = service
            .search_company(" From Software ", MetadataLanguage::French)
            .await
            .unwrap();
        assert_eq!(answer.companies, ["FromSoftware, Inc."]);
        assert_eq!(answer.items.len(), 1);
        assert_eq!(answer.igdb, SourceState::Disabled);
        let short = service
            .search_company("a", MetadataLanguage::French)
            .await
            .unwrap();
        assert!(short.companies.is_empty());
    }

    #[tokio::test]
    async fn kinds_are_cached_after_the_first_call() {
        let service = service().await;
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let fetch = |batch: Vec<i64>| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                Ok::<HashMap<i64, AppType>, MetadataError>(
                    batch
                        .into_iter()
                        .filter(|appid| *appid != 3)
                        .map(|appid| {
                            let kind = if appid == 2 {
                                AppType::Music
                            } else {
                                AppType::Game
                            };
                            (appid, kind)
                        })
                        .collect(),
                )
            }
        };
        let first = service.app_types_with(&[1, 2, 3, 1], &fetch).await;
        assert_eq!(first.len(), 3);
        assert_eq!(first[&1], Some(AppType::Game));
        assert_eq!(first[&2], Some(AppType::Music));
        assert_eq!(first[&3], None);
        let second = service.app_types_with(&[1, 2, 3], &fetch).await;
        assert_eq!(second, first);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn unreachable_store_keeps_the_names_rule() {
        let service = service().await;
        let kinds = service
            .app_types_with(&[10, 11], |_| async {
                Err::<HashMap<i64, AppType>, _>(MetadataError::Network("offline".into()))
            })
            .await;
        let mut items = vec![
            summary(10, "Hades"),
            summary(11, "Hades Original Soundtrack"),
        ];
        retain_games(&mut items, &kinds);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Hades");
    }

    #[tokio::test]
    async fn released_game_waits_for_the_search() {
        let service = service().await;
        let game = games::insert(
            &service.db,
            &NewGame {
                steam_appid: Some(42),
                title: "Future Game".into(),
                coming_soon: true,
                ..NewGame::default()
            },
        )
        .await
        .unwrap();
        let still_announced = service
            .check_releases_with(|game| async move {
                Ok::<_, MetadataError>(Some(NewGame {
                    title: game.title,
                    coming_soon: true,
                    ..NewGame::default()
                }))
            })
            .await
            .unwrap();
        assert!(still_announced.is_empty());

        let released = service
            .check_releases_with(|game| async move {
                Ok::<_, MetadataError>(Some(NewGame {
                    title: game.title,
                    release_date: Some("2026-12-04".into()),
                    release_date_label: Some("4 déc. 2026".into()),
                    ..NewGame::default()
                }))
            })
            .await
            .unwrap();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].id, game.id);
        assert_eq!(released[0].release_state, Some(ReleaseState::Released));
        assert_eq!(released[0].release_date.as_deref(), Some("2026-12-04"));
        // Checked once: the game is no longer waiting.
        let again = service
            .check_releases_with(|_| async { Ok::<_, MetadataError>(None) })
            .await
            .unwrap();
        assert!(again.is_empty());
    }
}
