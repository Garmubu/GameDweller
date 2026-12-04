//! Steam Store client (public, undocumented API — no key required).

use std::collections::HashSet;
use std::time::Duration;

use gd_core::games::{GameImages, Screenshot};
use serde::Deserialize;
use serde_json::Value;

use crate::dates::parse_release_date;
use crate::error::{MetadataError, MetadataResult};
use crate::http::check_status;
use crate::models::{
    DlcInfo, FeaturedSection, GameDetails, GameSource, GameSummary, MetadataLanguage,
};
use crate::rate_limit::RateLimiter;
use crate::text::plain_text;

const STORE_API: &str = "https://store.steampowered.com/api";

/// Steam CDN serving the library artwork.
pub const STEAM_ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps";

/// Vertical library cover (600×900).
pub fn cover_url(appid: i64) -> String {
    format!("{STEAM_ASSETS}/{appid}/library_600x900.jpg")
}

/// Library hero banner.
pub fn hero_url(appid: i64) -> String {
    format!("{STEAM_ASSETS}/{appid}/library_hero.jpg")
}

/// Transparent logo.
pub fn logo_url(appid: i64) -> String {
    format!("{STEAM_ASSETS}/{appid}/logo.png")
}

/// Horizontal header capsule.
pub fn header_url(appid: i64) -> String {
    format!("{STEAM_ASSETS}/{appid}/header.jpg")
}

pub struct SteamClient {
    http: reqwest::Client,
    limiter: RateLimiter,
}

impl SteamClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            // The store tolerates about 200 requests per 5 minutes.
            limiter: RateLimiter::new(Duration::from_millis(350)),
        }
    }

    async fn get_json(&self, url: &str, query: &[(&str, String)]) -> MetadataResult<Value> {
        self.limiter.acquire().await;
        let response = self.http.get(url).query(query).send().await?;
        match check_status(response) {
            Ok(response) => Ok(response.json::<Value>().await?),
            Err(MetadataError::RateLimited) => {
                self.limiter.back_off(Duration::from_secs(30)).await;
                Err(MetadataError::RateLimited)
            }
            Err(error) => Err(error),
        }
    }

    /// Searches the store.
    pub async fn search(
        &self,
        term: &str,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<GameSummary>> {
        let json = self
            .get_json(
                &format!("{STORE_API}/storesearch/"),
                &[
                    ("term", term.to_owned()),
                    ("l", language.steam_language().to_owned()),
                    ("cc", language.steam_country().to_owned()),
                ],
            )
            .await?;
        parse_search(&json)
    }

    /// Details of an application. Fails with [`MetadataError::NotFound`] for unknown ids.
    pub async fn details(
        &self,
        appid: i64,
        language: MetadataLanguage,
    ) -> MetadataResult<GameDetails> {
        let json = self
            .get_json(
                &format!("{STORE_API}/appdetails"),
                &[
                    ("appids", appid.to_string()),
                    ("l", language.steam_language().to_owned()),
                    ("cc", language.steam_country().to_owned()),
                ],
            )
            .await?;
        parse_details(&json, appid)
    }

    /// Highlights of the store front page.
    pub async fn featured(
        &self,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<FeaturedSection>> {
        let json = self
            .get_json(
                &format!("{STORE_API}/featuredcategories"),
                &[
                    ("l", language.steam_language().to_owned()),
                    ("cc", language.steam_country().to_owned()),
                ],
            )
            .await?;
        parse_featured(&json)
    }
}

#[derive(Deserialize)]
struct StoreSearch {
    #[serde(default)]
    items: Vec<StoreSearchItem>,
}

#[derive(Deserialize)]
struct StoreSearchItem {
    id: i64,
    name: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    tiny_image: Option<String>,
    #[serde(default)]
    platforms: Option<Platforms>,
}

#[derive(Deserialize, Default)]
struct Platforms {
    #[serde(default)]
    windows: bool,
}

/// Parses a `storesearch` response. Only Windows applications are kept.
pub fn parse_search(json: &Value) -> MetadataResult<Vec<GameSummary>> {
    let search: StoreSearch = serde_json::from_value(json.clone())?;
    Ok(search
        .items
        .into_iter()
        .filter(|item| item.kind.as_deref().is_none_or(|kind| kind == "app"))
        .filter(|item| item.platforms.as_ref().is_none_or(|p| p.windows))
        .map(|item| GameSummary {
            source: GameSource::Steam,
            source_id: item.id,
            title: item.name,
            cover: Some(cover_url(item.id)),
            cover_fallback: item.tiny_image.or_else(|| Some(header_url(item.id))),
            release_date: None,
            discount_percent: None,
            library_id: None,
        })
        .collect())
}

#[derive(Deserialize)]
struct AppData {
    #[serde(rename = "type", default)]
    kind: String,
    name: String,
    #[serde(default)]
    steam_appid: Option<i64>,
    #[serde(default)]
    short_description: Option<String>,
    #[serde(default)]
    header_image: Option<String>,
    #[serde(default)]
    capsule_image: Option<String>,
    #[serde(default)]
    dlc: Vec<i64>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    developers: Vec<String>,
    #[serde(default)]
    publishers: Vec<String>,
    #[serde(default)]
    screenshots: Vec<SteamScreenshot>,
    #[serde(default)]
    release_date: Option<ReleaseDate>,
}

#[derive(Deserialize)]
struct Named {
    description: String,
}

#[derive(Deserialize)]
struct SteamScreenshot {
    path_thumbnail: String,
    path_full: String,
}

#[derive(Deserialize)]
struct ReleaseDate {
    #[serde(default)]
    coming_soon: bool,
    #[serde(default)]
    date: String,
}

/// Parses an `appdetails` response for `appid`.
pub fn parse_details(json: &Value, appid: i64) -> MetadataResult<GameDetails> {
    let envelope = json
        .get(appid.to_string())
        .ok_or_else(|| MetadataError::Parse("missing application entry".into()))?;
    let success = envelope
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let data = envelope.get("data").filter(|data| data.is_object());
    let (true, Some(data)) = (success, data) else {
        return Err(MetadataError::NotFound(format!(
            "Steam application {appid}"
        )));
    };
    let app: AppData = serde_json::from_value(data.clone())?;
    let appid = app.steam_appid.unwrap_or(appid);
    let label = app
        .release_date
        .as_ref()
        .map(|date| date.date.trim().to_owned())
        .filter(|date| !date.is_empty());
    let header = app.header_image.clone().or_else(|| Some(header_url(appid)));
    Ok(GameDetails {
        source: GameSource::Steam,
        source_id: appid,
        steam_appid: Some(appid),
        igdb_id: None,
        title: app.name.trim().to_owned(),
        description: app
            .short_description
            .as_deref()
            .map(plain_text)
            .filter(|text| !text.is_empty()),
        release_date: label.as_deref().and_then(parse_release_date),
        release_date_label: label,
        coming_soon: app.release_date.is_some_and(|date| date.coming_soon),
        genres: app
            .genres
            .into_iter()
            .map(|genre| genre.description)
            .collect(),
        developers: app.developers,
        publishers: app.publishers,
        images: GameImages {
            cover: Some(cover_url(appid)),
            cover_fallback: app.capsule_image.or_else(|| header.clone()),
            hero: Some(hero_url(appid)),
            logo: Some(logo_url(appid)),
            header,
            screenshots: app
                .screenshots
                .into_iter()
                .map(|shot| Screenshot {
                    thumbnail: shot.path_thumbnail,
                    full: shot.path_full,
                })
                .collect(),
        },
        dlc_appids: if app.kind == "dlc" {
            Vec::new()
        } else {
            app.dlc
        },
        library_id: None,
    })
}

/// Converts the details of a DLC to its short description.
pub fn dlc_info(details: &GameDetails) -> DlcInfo {
    DlcInfo {
        appid: details.source_id,
        title: details.title.clone(),
        release_date_label: details.release_date_label.clone(),
        header: details.images.header.clone(),
    }
}

#[derive(Deserialize)]
struct FeaturedCategory {
    #[serde(default)]
    items: Vec<FeaturedItem>,
}

#[derive(Deserialize)]
struct FeaturedItem {
    id: i64,
    #[serde(rename = "type", default)]
    kind: i64,
    name: String,
    #[serde(default)]
    discount_percent: Option<i64>,
    #[serde(default)]
    discounted: bool,
    #[serde(default)]
    header_image: Option<String>,
    #[serde(default)]
    large_capsule_image: Option<String>,
    #[serde(default)]
    windows_available: Option<bool>,
}

/// Sections displayed on the Discover page, in this order.
pub const FEATURED_SECTIONS: [&str; 4] = ["new_releases", "top_sellers", "specials", "coming_soon"];

/// Parses a `featuredcategories` response.
pub fn parse_featured(json: &Value) -> MetadataResult<Vec<FeaturedSection>> {
    if !json.is_object() {
        return Err(MetadataError::Parse(
            "featured categories must be an object".into(),
        ));
    }
    let mut sections = Vec::new();
    for id in FEATURED_SECTIONS {
        let Some(value) = json.get(id) else {
            continue;
        };
        let Ok(category) = serde_json::from_value::<FeaturedCategory>(value.clone()) else {
            continue;
        };
        let mut seen = HashSet::new();
        let items: Vec<GameSummary> = category
            .items
            .into_iter()
            // Type 0 is an application (other types are bundles and packages).
            .filter(|item| item.kind == 0 && item.windows_available != Some(false))
            .filter(|item| seen.insert(item.id))
            .map(|item| GameSummary {
                source: GameSource::Steam,
                source_id: item.id,
                title: item.name,
                cover: Some(cover_url(item.id)),
                cover_fallback: item
                    .large_capsule_image
                    .or(item.header_image)
                    .or_else(|| Some(header_url(item.id))),
                release_date: None,
                discount_percent: item
                    .discount_percent
                    .filter(|percent| item.discounted && *percent > 0),
                library_id: None,
            })
            .collect();
        if !items.is_empty() {
            sections.push(FeaturedSection {
                id: id.to_owned(),
                items,
            });
        }
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_keeps_windows_applications() {
        let json = json!({
            "total": 3,
            "items": [
                { "type": "app", "name": "Portal 2", "id": 620, "tiny_image": "https://x/620.jpg",
                  "platforms": { "windows": true, "mac": true, "linux": true } },
                { "type": "app", "name": "Mac only", "id": 1, "platforms": { "windows": false } },
                { "type": "sub", "name": "Bundle", "id": 2 }
            ]
        });
        let results = parse_search(&json).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Portal 2");
        assert_eq!(results[0].source_id, 620);
        assert_eq!(results[0].cover.as_deref(), Some(cover_url(620).as_str()));
        assert_eq!(
            results[0].cover_fallback.as_deref(),
            Some("https://x/620.jpg")
        );
    }

    #[test]
    fn search_tolerates_empty_answers() {
        assert!(parse_search(&json!({ "total": 0 })).unwrap().is_empty());
    }

    fn details_fixture() -> Value {
        json!({
            "620": {
                "success": true,
                "data": {
                    "type": "game",
                    "name": "Portal 2 ",
                    "steam_appid": 620,
                    "short_description": "Un jeu de r&eacute;flexion <b>culte</b>.",
                    "header_image": "https://cdn/620/header.jpg",
                    "capsule_image": "https://cdn/620/capsule.jpg",
                    "dlc": [323180],
                    "genres": [{ "id": "1", "description": "Action" }, { "id": "2", "description": "Aventure" }],
                    "developers": ["Valve"],
                    "publishers": ["Valve"],
                    "screenshots": [{ "id": 0, "path_thumbnail": "https://t/1.jpg", "path_full": "https://f/1.jpg" }],
                    "release_date": { "coming_soon": false, "date": "18 avr. 2011" }
                }
            }
        })
    }

    #[test]
    fn details_are_parsed() {
        let details = parse_details(&details_fixture(), 620).unwrap();
        assert_eq!(details.title, "Portal 2");
        assert_eq!(
            details.description.as_deref(),
            Some("Un jeu de réflexion culte.")
        );
        assert_eq!(details.release_date.as_deref(), Some("2011-04-18"));
        assert_eq!(details.release_date_label.as_deref(), Some("18 avr. 2011"));
        assert_eq!(details.genres, ["Action", "Aventure"]);
        assert_eq!(details.dlc_appids, [323180]);
        assert_eq!(details.images.screenshots.len(), 1);
        assert_eq!(
            details.images.cover_fallback.as_deref(),
            Some("https://cdn/620/capsule.jpg")
        );
        assert_eq!(details.to_new_game().steam_appid, Some(620));
    }

    #[test]
    fn unknown_application_is_not_found() {
        let json = json!({ "1": { "success": false } });
        assert!(matches!(
            parse_details(&json, 1),
            Err(MetadataError::NotFound(_))
        ));
        let json = json!({ "1": { "success": true, "data": [] } });
        assert!(matches!(
            parse_details(&json, 1),
            Err(MetadataError::NotFound(_))
        ));
        assert!(matches!(
            parse_details(&json!({}), 1),
            Err(MetadataError::Parse(_))
        ));
    }

    #[test]
    fn featured_sections_keep_applications_in_order() {
        let json = json!({
            "specials": { "id": "cat_specials", "items": [
                { "id": 10, "type": 0, "name": "Promo", "discounted": true, "discount_percent": 50,
                  "large_capsule_image": "https://c/10.jpg", "windows_available": true },
                { "id": 11, "type": 1, "name": "Package" }
            ]},
            "new_releases": { "id": "cat_new", "items": [
                { "id": 20, "type": 0, "name": "New" },
                { "id": 20, "type": 0, "name": "New (duplicate)" }
            ]},
            "top_sellers": { "id": "cat_top", "items": [] },
            "genres": { "id": "cat_genres" }
        });
        let sections = parse_featured(&json).unwrap();
        let ids: Vec<_> = sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["new_releases", "specials"]);
        assert_eq!(sections[0].items.len(), 1);
        assert_eq!(sections[1].items[0].discount_percent, Some(50));
        assert_eq!(
            sections[1].items[0].cover_fallback.as_deref(),
            Some("https://c/10.jpg")
        );
    }
}
