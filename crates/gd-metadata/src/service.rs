//! Metadata service: combines the sources, the local cache and the library.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use gd_core::Database;
use gd_core::games;
use gd_core::metadata_cache;
use gd_core::secrets::{SharedSecretStore, names};
use gd_core::time::now_ms;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::RwLock;

use crate::error::{MetadataError, MetadataResult};
use crate::http;
use crate::igdb::{IgdbClient, IgdbCredentials, IgdbGame};
use crate::models::{
    DlcInfo, FeaturedResponse, Fetched, GameDetails, GameSource, GameSummary, MetadataLanguage,
    SearchResponse, SourceState,
};
use crate::steam::{self, SteamClient};
use crate::text::comparable_title;

const SEARCH_TTL: Duration = Duration::from_secs(60 * 60);
const DETAILS_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const FEATURED_TTL: Duration = Duration::from_secs(30 * 60);
const IGDB_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Maximum number of DLC names fetched for a game.
const MAX_DLC: usize = 30;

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
        if term.chars().count() < 2 {
            return Ok(SearchResponse {
                items: Vec::new(),
                steam: SourceState::Ok,
                igdb: SourceState::Disabled,
                stale: false,
            });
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
                            let games = client.search(term).await?;
                            Ok::<Vec<(Option<i64>, GameDetails)>, MetadataError>(
                                games
                                    .into_iter()
                                    .map(|game| (game.steam_appid, game.details))
                                    .collect(),
                            )
                        })
                        .await,
                    )
                }
            }
        };
        let (steam_result, igdb_result) = tokio::join!(steam_future, igdb_future);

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

        self.mark_library(&mut items).await?;
        Ok(SearchResponse {
            items,
            steam: steam_state,
            igdb: igdb_state,
            stale,
        })
    }

    /// Highlights of the Discover page.
    pub async fn featured(&self, language: MetadataLanguage) -> MetadataResult<FeaturedResponse> {
        let key = format!("steam:featured:{}", language.code());
        let fetched = self
            .cached(&key, "steam", FEATURED_TTL, || {
                self.steam.featured(language)
            })
            .await?;
        let mut sections = fetched.value;
        for section in &mut sections {
            self.mark_library(&mut section.items).await?;
        }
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
                let key = format!("steam:details:{}:{id}", language.code());
                self.cached(&key, "steam", DETAILS_TTL, || {
                    self.steam.details(id, language)
                })
                .await?
                .value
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

    /// Names of the DLCs of a Steam game. DLCs that cannot be fetched are skipped.
    pub async fn dlcs(
        &self,
        appid: i64,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<DlcInfo>> {
        let details = self.details(GameSource::Steam, appid, language).await?;
        let mut dlcs = Vec::new();
        for dlc_appid in details.dlc_appids.into_iter().take(MAX_DLC) {
            match self.details(GameSource::Steam, dlc_appid, language).await {
                Ok(dlc) => dlcs.push(steam::dlc_info(&dlc)),
                Err(MetadataError::NotFound(_)) => {}
                Err(error) => {
                    tracing::debug!(%error, dlc_appid, "skipping DLC");
                    if matches!(error, MetadataError::RateLimited) {
                        break;
                    }
                }
            }
        }
        Ok(dlcs)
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
}
