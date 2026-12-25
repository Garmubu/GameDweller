//! IGDB client (optional). Uses the Twitch application credentials of the user.

use std::time::Duration;

use gd_common::time::now_secs;
use gd_core::games::{GameImages, Screenshot};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::companies;
use crate::dates::unix_to_iso_date;
use crate::error::{MetadataError, MetadataResult};
use crate::http::check_status;
use crate::models::{GameDetails, GameSource, GameSummary};
use crate::rate_limit::RateLimiter;
use crate::text::plain_text;

const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
const API_URL: &str = "https://api.igdb.com/v4";
const IMAGE_URL: &str = "https://images.igdb.com/igdb/image/upload";

/// IGDB platform id of "PC (Microsoft Windows)".
const PLATFORM_WINDOWS: i64 = 6;
/// IGDB game types that are games by themselves: neither DLC, bundles, mods nor updates.
const FULL_GAMES: &str = "0,4,6,8,9,10,11,12";
/// Theme of the games about sexual content.
const EROTIC_THEME: &str = "erotic";
/// Results that IGDB gives at most for a request.
const MAX_RESULTS: usize = 500;
/// IGDB external game source id of Steam.
const EXTERNAL_STEAM: i64 = 1;

const FIELDS: &str = "name,slug,summary,first_release_date,genres.name,cover.image_id,\
     themes.slug,screenshots.image_id,artworks.image_id,external_games.uid,external_games.category,\
     external_games.external_game_source";

/// Application credentials created by the user on the Twitch developer console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgdbCredentials {
    pub client_id: String,
    pub client_secret: String,
}

struct Token {
    value: String,
    expires_at: Instant,
}

pub struct IgdbClient {
    http: reqwest::Client,
    credentials: IgdbCredentials,
    token: Mutex<Option<Token>>,
    limiter: RateLimiter,
}

/// An IGDB game, with the Steam application id when IGDB knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IgdbGame {
    pub details: GameDetails,
    pub steam_appid: Option<i64>,
    /// Sexual content is what the game is about.
    pub sexual: bool,
}

impl IgdbClient {
    pub fn new(http: reqwest::Client, credentials: IgdbCredentials) -> Self {
        Self {
            http,
            credentials,
            token: Mutex::new(None),
            // IGDB allows 4 requests per second.
            limiter: RateLimiter::new(Duration::from_millis(260)),
        }
    }

    async fn access_token(&self, force_refresh: bool) -> MetadataResult<String> {
        let mut token = self.token.lock().await;
        if !force_refresh
            && let Some(current) = token.as_ref()
            && current.expires_at > Instant::now()
        {
            return Ok(current.value.clone());
        }
        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: String,
            expires_in: u64,
        }
        let response = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", self.credentials.client_id.as_str()),
                ("client_secret", self.credentials.client_secret.as_str()),
                ("grant_type", "client_credentials"),
            ])
            .send()
            .await?;
        let status = response.status().as_u16();
        if matches!(status, 400 | 401 | 403) {
            return Err(MetadataError::Auth(
                "Twitch rejected the Client ID or the Client Secret".into(),
            ));
        }
        let parsed: TokenResponse = check_status(response)?.json().await?;
        let lifetime = Duration::from_secs(parsed.expires_in.saturating_sub(120).max(60));
        *token = Some(Token {
            value: parsed.access_token.clone(),
            expires_at: Instant::now() + lifetime,
        });
        Ok(parsed.access_token)
    }

    async fn query<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        body: String,
    ) -> MetadataResult<Vec<T>> {
        for attempt in 0..2 {
            let token = self.access_token(attempt > 0).await?;
            self.limiter.acquire().await;
            let response = self
                .http
                .post(format!("{API_URL}/{endpoint}"))
                .header("Client-ID", &self.credentials.client_id)
                .bearer_auth(&token)
                .body(body.clone())
                .send()
                .await?;
            if response.status().as_u16() == 401 && attempt == 0 {
                continue;
            }
            if response.status().as_u16() == 429 {
                self.limiter.back_off(Duration::from_secs(2)).await;
            }
            return Ok(check_status(response)?.json().await?);
        }
        Err(MetadataError::Auth("IGDB rejected the access token".into()))
    }

    /// Checks the credentials with a token request and a trivial query.
    pub async fn test(&self) -> MetadataResult<()> {
        self.access_token(true).await?;
        self.query::<RawGame>("games", "fields name; limit 1;".into())
            .await
            .map(|_| ())
    }

    /// Searches PC games.
    pub async fn search(&self, term: &str) -> MetadataResult<Vec<IgdbGame>> {
        let body = format!(
            "search \"{}\"; fields {FIELDS}; where platforms = ({PLATFORM_WINDOWS}); limit 20;",
            sanitize(term)
        );
        self.games(body).await
    }

    async fn games(&self, body: String) -> MetadataResult<Vec<IgdbGame>> {
        let games = self.query("games", body).await?;
        Ok(games.into_iter().map(convert).collect())
    }

    /// Publishers and studios that answer what was typed, or that are one of `known`, with
    /// their PC games.
    pub async fn company_games(
        &self,
        typed: &str,
        known: &[String],
    ) -> MetadataResult<(Vec<String>, Vec<IgdbGame>)> {
        let found: Vec<RawCompany> = self
            .query("companies", companies_query(typed, known))
            .await?;
        let names = companies::matching(
            typed,
            found
                .iter()
                .map(|company| (company.name.clone(), 1))
                .collect(),
        );
        let ids: Vec<String> = found
            .iter()
            .filter(|company| {
                names.contains(&company.name)
                    || known
                        .iter()
                        .any(|name| companies::same_company(name, &company.name))
            })
            .map(|company| company.id.to_string())
            .collect();
        if ids.is_empty() {
            return Ok((names, Vec::new()));
        }
        let body = format!(
            "fields {FIELDS}; where platforms = ({PLATFORM_WINDOWS}) & game_type = ({FULL_GAMES}) \
             & version_parent = null & involved_companies.company = ({}) \
             & (involved_companies.publisher = true | involved_companies.developer = true); \
             limit {MAX_RESULTS};",
            ids.join(",")
        );
        Ok((names, self.games(body).await?))
    }

    /// Details of a game.
    pub async fn game(&self, id: i64) -> MetadataResult<IgdbGame> {
        let body = format!("fields {FIELDS}; where id = {id};");
        self.games(body)
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| MetadataError::NotFound(format!("IGDB game {id}")))
    }
}

/// Removes characters that would break the Apicalypse query string.
fn sanitize(term: &str) -> String {
    term.chars()
        .filter(|c| *c != '"' && *c != '\\' && *c != ';' && !c.is_control())
        .collect()
}

/// Request for the companies whose name starts with what was typed, in one word as well, or
/// with a known name (without what follows a comma: ", Inc.").
fn companies_query(typed: &str, known: &[String]) -> String {
    let joined: String = typed.split_whitespace().collect();
    let mut starts: Vec<String> = Vec::new();
    for name in [typed, &joined]
        .into_iter()
        .chain(known.iter().filter_map(|name| name.split(',').next()))
    {
        let start = format!("name ~ \"{}\"*", sanitize(name.trim()));
        if !starts.contains(&start) {
            starts.push(start);
        }
    }
    format!("fields name; where {}; limit 50;", starts.join(" | "))
}

pub fn image_url(size: &str, image_id: &str) -> String {
    format!("{IMAGE_URL}/t_{size}/{image_id}.jpg")
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawGame {
    id: i64,
    name: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    first_release_date: Option<i64>,
    #[serde(default)]
    genres: Vec<RawNamed>,
    #[serde(default)]
    themes: Vec<RawTheme>,
    #[serde(default)]
    cover: Option<RawImage>,
    #[serde(default)]
    screenshots: Vec<RawImage>,
    #[serde(default)]
    artworks: Vec<RawImage>,
    #[serde(default)]
    external_games: Vec<RawExternal>,
}

#[derive(Debug, Deserialize)]
struct RawCompany {
    id: i64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct RawNamed {
    name: String,
}

#[derive(Debug, Deserialize)]
struct RawTheme {
    #[serde(default)]
    slug: String,
}

#[derive(Debug, Deserialize)]
struct RawImage {
    image_id: String,
}

#[derive(Debug, Deserialize)]
struct RawExternal {
    #[serde(default)]
    uid: Option<String>,
    #[serde(default)]
    category: Option<i64>,
    #[serde(default)]
    external_game_source: Option<i64>,
}

fn convert(raw: RawGame) -> IgdbGame {
    let steam_appid = raw
        .external_games
        .iter()
        .filter(|ext| {
            ext.external_game_source == Some(EXTERNAL_STEAM) || ext.category == Some(EXTERNAL_STEAM)
        })
        .find_map(|ext| ext.uid.as_deref().and_then(|uid| uid.parse::<i64>().ok()));
    let cover = raw
        .cover
        .as_ref()
        .map(|image| image_url("cover_big_2x", &image.image_id));
    let wide = raw.artworks.first().or(raw.screenshots.first());
    let hero = wide.map(|image| image_url("1080p", &image.image_id));
    // Landscape cards: an artwork, otherwise a screenshot (889 × 500).
    let landscape = wide.map(|image| image_url("screenshot_big", &image.image_id));
    let release_date = raw.first_release_date.map(unix_to_iso_date);
    let coming_soon = raw.first_release_date.is_some_and(|date| date > now_secs());
    let title = raw.name.trim().to_owned();
    let is_game = !crate::app_types::is_non_game_name(&title);
    IgdbGame {
        steam_appid,
        sexual: raw.themes.iter().any(|theme| theme.slug == EROTIC_THEME),
        details: GameDetails {
            source: GameSource::Igdb,
            source_id: raw.id,
            steam_appid: None,
            igdb_id: Some(raw.id),
            title,
            description: raw
                .summary
                .as_deref()
                .map(plain_text)
                .filter(|text| !text.is_empty()),
            release_date_label: release_date.clone(),
            release_date,
            coming_soon,
            genres: raw.genres.into_iter().map(|genre| genre.name).collect(),
            developers: Vec::new(),
            publishers: Vec::new(),
            images: GameImages {
                cover: cover.clone(),
                cover_fallback: hero.clone(),
                hero: hero.clone(),
                logo: None,
                header: hero,
                landscape,
                screenshots: raw
                    .screenshots
                    .iter()
                    .map(|image| Screenshot {
                        thumbnail: image_url("screenshot_med", &image.image_id),
                        full: image_url("1080p", &image.image_id),
                    })
                    .collect(),
            },
            dlc_appids: Vec::new(),
            library_id: None,
            app_type: None,
            is_game,
        },
    }
}

impl IgdbGame {
    pub fn summary(&self) -> GameSummary {
        GameSummary {
            source: GameSource::Igdb,
            source_id: self.details.source_id,
            title: self.details.title.clone(),
            cover: self.details.images.cover.clone(),
            cover_fallback: self.details.images.cover_fallback.clone(),
            landscape: self.details.images.landscape.clone(),
            release_date: self.details.release_date.clone(),
            library_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_games_and_detects_steam() {
        let raw: Vec<RawGame> = serde_json::from_value(json!([
            {
                "id": 7346,
                "name": "The Legend of Zelda",
                "summary": "An &quot;adventure&quot;",
                "first_release_date": 1583971200,
                "genres": [{ "id": 31, "name": "Adventure" }],
                "cover": { "id": 1, "image_id": "co1abc" },
                "screenshots": [{ "id": 2, "image_id": "sc1" }],
                "external_games": [{ "id": 3, "uid": "620", "external_game_source": 1 }]
            },
            { "id": 9, "name": "Minimal", "themes": [{ "id": 1, "slug": "action" }, { "id": 42, "slug": "erotic" }] }
        ]))
        .unwrap();
        let games: Vec<IgdbGame> = raw.into_iter().map(convert).collect();
        assert_eq!(games[0].steam_appid, Some(620));
        assert_eq!(games[0].details.release_date.as_deref(), Some("2020-03-12"));
        assert_eq!(
            games[0].details.description.as_deref(),
            Some("An \"adventure\"")
        );
        assert_eq!(
            games[0].details.images.cover.as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_cover_big_2x/co1abc.jpg")
        );
        assert_eq!(games[0].details.genres, ["Adventure"]);
        assert!(!games[0].sexual);
        assert!(games[1].sexual);
        assert_eq!(games[1].steam_appid, None);
        assert_eq!(games[1].details.images.cover, None);
        assert_eq!(games[1].summary().source, GameSource::Igdb);
    }

    #[test]
    fn landscape_images_prefer_artworks_then_screenshots() {
        let raw: Vec<RawGame> = serde_json::from_value(json!([
            {
                "id": 1, "name": "Artwork",
                "artworks": [{ "id": 1, "image_id": "ar1" }],
                "screenshots": [{ "id": 2, "image_id": "sc1" }]
            },
            { "id": 2, "name": "Screenshot", "screenshots": [{ "id": 3, "image_id": "sc2" }] },
            { "id": 3, "name": "Cover only", "cover": { "id": 4, "image_id": "co3" } }
        ]))
        .unwrap();
        let games: Vec<IgdbGame> = raw.into_iter().map(convert).collect();
        assert_eq!(
            games[0].summary().landscape.as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_screenshot_big/ar1.jpg")
        );
        assert_eq!(
            games[1].details.images.landscape.as_deref(),
            Some("https://images.igdb.com/igdb/image/upload/t_screenshot_big/sc2.jpg")
        );
        // No wide image: the cards show the cover on a blurred copy of itself.
        assert_eq!(games[2].details.images.landscape, None);
        assert!(games[2].details.images.cover.is_some());
    }

    #[test]
    fn companies_are_searched_with_and_without_spaces() {
        assert_eq!(
            companies_query("from software", &["FromSoftware, Inc.".into()]),
            "fields name; where name ~ \"from software\"* | name ~ \"fromsoftware\"* \
             | name ~ \"FromSoftware\"*; limit 50;"
        );
        assert_eq!(
            companies_query("Valve", &["Valve".into()]),
            "fields name; where name ~ \"Valve\"*; limit 50;"
        );
    }

    #[test]
    fn sanitize_removes_query_breakers() {
        assert_eq!(sanitize("Zelda\"; fields *;"), "Zelda fields *");
    }
}
