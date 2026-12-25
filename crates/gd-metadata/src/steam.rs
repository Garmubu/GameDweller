//! Steam Store client (public, undocumented API — no key required).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gd_common::html::unescape;
use gd_core::games::{GameImages, Screenshot};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app_types::{self, AppInfo, AppType};
use crate::companies;
use crate::dates::{parse_release_date, unix_to_iso_date};
use crate::error::{MetadataError, MetadataResult};
use crate::http::check_status;
use crate::models::{
    DlcInfo, FeaturedSection, GameDetails, GameSource, GameSummary, MetadataLanguage,
};
use crate::rate_limit::RateLimiter;
use crate::text::plain_text;

const STORE_API: &str = "https://store.steampowered.com/api";

/// Store service giving the kind of many applications in one request.
const STORE_ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1";

/// Applications asked in one `GetItems` request.
pub const ITEMS_BATCH: usize = 50;

/// Search page of the store: the only one that lists the games of a publisher or a studio.
const STORE_SEARCH: &str = "https://store.steampowered.com/search/results/";

/// Category of the games on this page.
const GAMES_CATEGORY: &str = "998";

/// Results asked in one page, and pages read at most for a company.
const LIST_PAGE: usize = 100;
const LIST_PAGES: usize = 10;

/// Steam CDN serving the pictures of the store.
const STORE_ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets";

/// Folder of the library artwork on this CDN.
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

/// A publisher or a studio, and what the games found show of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Company {
    /// Exact name, as the store writes it.
    pub name: String,
    pub publisher: bool,
    pub developer: bool,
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

    /// Kind and content of each application (at most [`ITEMS_BATCH`] ids). Applications unknown
    /// to the store are missing from the result.
    pub async fn app_infos(&self, appids: &[i64]) -> MetadataResult<HashMap<i64, AppInfo>> {
        let wanted = json!({ "include_tag_count": app_types::TAGS_READ });
        let json = self
            .store_items(appids, MetadataLanguage::English, wanted)
            .await?;
        Ok(parse_app_infos(&json))
    }

    /// Short description of each DLC (at most [`ITEMS_BATCH`] ids), in the order of the ids.
    /// The DLCs unknown to the store are missing from the result.
    pub async fn dlcs(
        &self,
        appids: &[i64],
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<DlcInfo>> {
        let wanted = json!({ "include_release": true, "include_assets": true });
        let json = self.store_items(appids, language, wanted).await?;
        Ok(parse_dlcs(&json, appids))
    }

    /// Names of the publishers and studios that answer what was typed. The search of the store
    /// also looks at them: the games it finds give the exact names.
    pub async fn companies(&self, typed: &str) -> MetadataResult<Vec<Company>> {
        let language = MetadataLanguage::English;
        let page = self.list("term", typed, 0, ITEMS_BATCH, language).await?;
        let appids: Vec<i64> = page.games.iter().map(|game| game.source_id).collect();
        let wanted = json!({ "include_basic_info": true });
        let json = self.store_items(&appids, language, wanted).await?;
        Ok(matching_companies(typed, &json))
    }

    /// Games published or developed by a company.
    pub async fn company_games(
        &self,
        company: &Company,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<GameSummary>> {
        let list = |wanted: bool, role: &'static str| async move {
            if wanted {
                self.full_list(role, &company.name, language).await
            } else {
                Ok(Vec::new())
            }
        };
        let (published, developed) = tokio::join!(
            list(company.publisher, "publisher"),
            list(company.developer, "developer"),
        );
        let mut games = published?;
        games.extend(developed?);
        Ok(games)
    }

    async fn full_list(
        &self,
        filter: &str,
        value: &str,
        language: MetadataLanguage,
    ) -> MetadataResult<Vec<GameSummary>> {
        let mut games = Vec::new();
        for page in 0..LIST_PAGES {
            let found = self
                .list(filter, value, page * LIST_PAGE, LIST_PAGE, language)
                .await?;
            games.extend(found.games);
            if found.results < LIST_PAGE {
                break;
            }
        }
        Ok(games)
    }

    /// One page of the Windows games of the store that pass a filter.
    async fn list(
        &self,
        filter: &str,
        value: &str,
        start: usize,
        count: usize,
        language: MetadataLanguage,
    ) -> MetadataResult<ListPage> {
        let json = self
            .get_json(
                STORE_SEARCH,
                &[
                    ("json", "1".to_owned()),
                    (filter, value.to_owned()),
                    ("category1", GAMES_CATEGORY.to_owned()),
                    ("os", "win".to_owned()),
                    ("start", start.to_string()),
                    ("count", count.to_string()),
                    ("l", language.steam_language().to_owned()),
                    ("cc", language.steam_country().to_owned()),
                ],
            )
            .await?;
        parse_list(&json)
    }

    /// Pictures of the games of a list (at most [`ITEMS_BATCH`]), whose address cannot be guessed
    /// for the recent games. Returns their kind and content.
    pub async fn complete(
        &self,
        games: &mut [GameSummary],
    ) -> MetadataResult<HashMap<i64, AppInfo>> {
        let appids: Vec<i64> = games.iter().map(|game| game.source_id).collect();
        let wanted = json!({
            "include_assets": true,
            "include_tag_count": app_types::TAGS_READ,
        });
        let json = self
            .store_items(&appids, MetadataLanguage::English, wanted)
            .await?;
        let items = found_items(&json);
        for game in games {
            let Some(item) = items.get(&game.source_id) else {
                continue;
            };
            if let Some(header) = item.picture(|assets| &assets.header) {
                game.cover_fallback = Some(header.clone());
                game.landscape = Some(header);
            }
            if let Some(cover) = item.picture(|assets| &assets.library_capsule) {
                game.cover = Some(cover);
            }
        }
        Ok(infos(&items))
    }

    /// Asks the store for many applications in one request.
    async fn store_items(
        &self,
        appids: &[i64],
        language: MetadataLanguage,
        wanted: Value,
    ) -> MetadataResult<Value> {
        if appids.is_empty() {
            return Ok(Value::Null);
        }
        let ids: Vec<Value> = appids
            .iter()
            .map(|appid| json!({ "appid": appid }))
            .collect();
        let input = json!({
            "ids": ids,
            "context": {
                "language": language.steam_language(),
                "country_code": language.steam_country(),
            },
            "data_request": wanted,
        });
        self.get_json(STORE_ITEMS, &[("input_json", input.to_string())])
            .await
    }
}

#[derive(Deserialize)]
struct StoreItems {
    #[serde(default)]
    response: StoreItemsResponse,
}

#[derive(Deserialize, Default)]
struct StoreItemsResponse {
    #[serde(default)]
    store_items: Vec<StoreItem>,
}

#[derive(Deserialize)]
struct StoreItem {
    #[serde(default)]
    appid: Option<i64>,
    #[serde(default)]
    success: Option<i64>,
    /// `EStoreAppType`; the default value (0, a game) may be left out.
    #[serde(rename = "type", default)]
    kind: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    release: Option<StoreRelease>,
    #[serde(default)]
    assets: Option<StoreAssets>,
    #[serde(default)]
    basic_info: Option<StoreBasicInfo>,
    #[serde(default)]
    content_descriptorids: Vec<i64>,
    #[serde(default)]
    tags: Vec<StoreTag>,
}

#[derive(Deserialize)]
struct StoreTag {
    #[serde(default)]
    tagid: i64,
}

#[derive(Deserialize)]
struct StoreBasicInfo {
    #[serde(default)]
    publishers: Vec<StoreCompany>,
    #[serde(default)]
    developers: Vec<StoreCompany>,
}

#[derive(Deserialize)]
struct StoreCompany {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct StoreRelease {
    /// Unix timestamp, in seconds.
    #[serde(default)]
    steam_release_date: Option<i64>,
}

#[derive(Deserialize)]
struct StoreAssets {
    /// `steam/apps/2778580/${FILENAME}?t=1718900000`
    #[serde(default)]
    asset_url_format: Option<String>,
    #[serde(default)]
    header: Option<String>,
    /// Vertical cover.
    #[serde(default)]
    library_capsule: Option<String>,
}

impl StoreItem {
    /// Address of a picture: the header is not always named `header.jpg`.
    fn picture(&self, name: impl Fn(&StoreAssets) -> &Option<String>) -> Option<String> {
        let assets = self.assets.as_ref()?;
        let path = assets
            .asset_url_format
            .as_ref()?
            .replace("${FILENAME}", name(assets).as_ref()?);
        Some(format!("{STORE_ASSETS}/{path}"))
    }
}

/// Applications found in an `IStoreBrowseService/GetItems` response, by identifier.
fn found_items(json: &Value) -> HashMap<i64, StoreItem> {
    let Ok(items) = serde_json::from_value::<StoreItems>(json.clone()) else {
        return HashMap::new();
    };
    items
        .response
        .store_items
        .into_iter()
        .filter(|item| item.success == Some(1))
        .filter_map(|item| Some((item.appid?, item)))
        .collect()
}

/// Kind and content of each application of a `GetItems` response.
fn parse_app_infos(json: &Value) -> HashMap<i64, AppInfo> {
    infos(&found_items(json))
}

fn infos(items: &HashMap<i64, StoreItem>) -> HashMap<i64, AppInfo> {
    items
        .iter()
        .map(|(appid, item)| {
            let tags: Vec<i64> = item.tags.iter().map(|tag| tag.tagid).collect();
            let info = AppInfo {
                kind: AppType::from_store_type(item.kind),
                sexual: app_types::is_sexual(&item.content_descriptorids, &tags),
            };
            (*appid, info)
        })
        .collect()
}

/// Publishers and studios of a `GetItems` response that answer what was typed, the ones with
/// the most games first.
fn matching_companies(typed: &str, json: &Value) -> Vec<Company> {
    let mut games: HashMap<String, usize> = HashMap::new();
    let mut publishers = HashSet::new();
    let mut developers = HashSet::new();
    for info in found_items(json)
        .into_values()
        .filter_map(|item| item.basic_info)
    {
        let names = |companies: Vec<StoreCompany>| -> HashSet<String> {
            companies
                .into_iter()
                .map(|company| company.name)
                .filter(|name| !name.trim().is_empty())
                .collect()
        };
        let published = names(info.publishers);
        let developed = names(info.developers);
        for name in published.union(&developed) {
            *games.entry(name.clone()).or_default() += 1;
        }
        publishers.extend(published);
        developers.extend(developed);
    }
    companies::matching(typed, games)
        .into_iter()
        .enumerate()
        .map(|(rank, name)| Company {
            // Both lists are read for the main one: its other games may not be in the answer.
            // The store limits the requests, so the others only get the lists they are in.
            publisher: rank == 0 || publishers.contains(&name),
            developer: rank == 0 || developers.contains(&name),
            name,
        })
        .collect()
}

/// A page of the search page of the store.
#[derive(Debug, Default)]
struct ListPage {
    games: Vec<GameSummary>,
    /// Results of the page, bundles included: fewer than asked on the last page.
    results: usize,
}

/// Parses a search page asked as JSON: a name and a picture for each result. The address of
/// the picture tells the applications from the packages and bundles, and holds their id.
fn parse_list(json: &Value) -> MetadataResult<ListPage> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        items: Vec<ListItem>,
    }
    #[derive(Deserialize)]
    struct ListItem {
        #[serde(default)]
        name: String,
        #[serde(default)]
        logo: String,
    }
    let list: List = serde_json::from_value(json.clone())?;
    let results = list.items.len();
    let games = list
        .items
        .into_iter()
        .filter_map(|item| {
            let (_, path) = item.logo.split_once("/steam/apps/")?;
            let appid: i64 = path.split('/').next()?.parse().ok()?;
            Some(GameSummary {
                source: GameSource::Steam,
                source_id: appid,
                // the names of this page are escaped, even as JSON
                title: unescape(&item.name),
                cover: Some(cover_url(appid)),
                cover_fallback: Some(header_url(appid)),
                landscape: Some(header_url(appid)),
                release_date: None,
                library_id: None,
            })
        })
        .collect();
    Ok(ListPage { games, results })
}

/// The DLCs of a `GetItems` response, in the order of `appids`.
fn parse_dlcs(json: &Value, appids: &[i64]) -> Vec<DlcInfo> {
    let mut items = found_items(json);
    appids
        .iter()
        .filter_map(|appid| items.remove(appid))
        .filter(|item| !item.name.is_empty())
        .filter_map(|item| {
            let appid = item.appid?;
            let kind = AppType::from_store_type(item.kind);
            Some(DlcInfo {
                appid,
                release_date: item
                    .release
                    .as_ref()
                    .and_then(|release| release.steam_release_date)
                    .filter(|date| *date > 0)
                    .map(unix_to_iso_date),
                header: Some(
                    item.picture(|assets| &assets.header)
                        .unwrap_or_else(|| header_url(appid)),
                ),
                extra: kind == AppType::Music || names_an_extra(&item.name),
                title: item.name,
            })
        })
        .collect()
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
            landscape: Some(header_url(item.id)),
            release_date: None,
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
    let app_type = (!app.kind.trim().is_empty()).then(|| AppType::from_details_type(&app.kind));
    let title = app.name.trim().to_owned();
    let is_game = app_types::is_game(appid, &title, app_type);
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
        title,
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
            landscape: header.clone(),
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
        dlc_appids: if app_type == Some(AppType::Dlc) {
            Vec::new()
        } else {
            app.dlc
        },
        library_id: None,
        app_type,
        is_game,
    })
}

/// Whether a title is the one of a soundtrack, an artbook or a wallpaper: the store also sells
/// them as DLC.
fn names_an_extra(title: &str) -> bool {
    const WORDS: &[&str] = &["soundtrack", "ost", "artbook", "wallpaper", "wallpapers"];
    let title = title.to_lowercase();
    title.contains("art book")
        || title
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| WORDS.contains(&word))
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
    header_image: Option<String>,
    #[serde(default)]
    large_capsule_image: Option<String>,
    #[serde(default)]
    windows_available: Option<bool>,
}

/// Sections displayed on the Discover page, in this order. Promotions are left out: games are
/// not bought through GameDweller.
pub const FEATURED_SECTIONS: [&str; 3] = ["new_releases", "top_sellers", "coming_soon"];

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
                // Same width/height ratio on every card: the header, not the capsule.
                landscape: item
                    .header_image
                    .clone()
                    .or_else(|| Some(header_url(item.id))),
                cover_fallback: item
                    .large_capsule_image
                    .or(item.header_image)
                    .or_else(|| Some(header_url(item.id))),
                release_date: None,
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
    use crate::app_types::SexualContent;
    use serde_json::json;

    #[test]
    fn extras_are_told_apart_from_the_dlc() {
        for title in [
            "ELDEN RING Shadow of the Erdtree Digital Artbook & Original Soundtrack",
            "Hades OST",
            "Celeste - Art Book",
        ] {
            assert!(names_an_extra(title), "{title}");
        }
        for title in [
            "ELDEN RING Shadow of the Erdtree",
            "Lost Legacy",
            "Ghost Pack",
        ] {
            assert!(!names_an_extra(title), "{title}");
        }
    }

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
        assert_eq!(
            results[0].landscape.as_deref(),
            Some(header_url(620).as_str())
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
        assert_eq!(
            details.images.landscape.as_deref(),
            Some("https://cdn/620/header.jpg")
        );
        assert_eq!(details.to_new_game().steam_appid, Some(620));
        // Without `header_image`, the header of the Steam CDN.
        let mut fixture = details_fixture();
        fixture["620"]["data"]
            .as_object_mut()
            .unwrap()
            .remove("header_image");
        assert_eq!(
            parse_details(&fixture, 620).unwrap().images.landscape,
            Some(header_url(620))
        );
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
                { "id": 10, "type": 0, "name": "Promo", "discounted": true, "discount_percent": 50 }
            ]},
            "coming_soon": { "id": "cat_comingsoon", "items": [
                { "id": 30, "type": 0, "name": "Soon", "large_capsule_image": "https://c/30.jpg",
                  "header_image": "https://c/30/header.jpg", "windows_available": true },
                { "id": 31, "type": 1, "name": "Package" },
                { "id": 32, "type": 0, "name": "Mac only", "windows_available": false }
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
        // No promotions: games are not bought through GameDweller.
        assert_eq!(ids, ["new_releases", "coming_soon"]);
        assert_eq!(sections[0].items.len(), 1);
        assert_eq!(sections[1].items.len(), 1);
        assert_eq!(
            sections[1].items[0].cover_fallback.as_deref(),
            Some("https://c/30.jpg")
        );
        // Landscape cards use the header rather than the larger capsule.
        assert_eq!(
            sections[1].items[0].landscape.as_deref(),
            Some("https://c/30/header.jpg")
        );
        assert_eq!(
            sections[0].items[0].landscape.as_deref(),
            Some(header_url(20).as_str())
        );
    }

    /// Answer of `IStoreBrowseService/GetItems` recorded in December 2026 (trimmed).
    fn store_items_fixture() -> Value {
        json!({ "response": { "store_items": [
            { "item_type": 0, "id": 1675200, "success": 1, "visible": true, "name": "Steam Deck",
              "appid": 1675200, "type": 10 },
            { "item_type": 0, "id": 1675180, "success": 1, "visible": true,
              "name": "Steam Deck Deposit", "appid": 1675180, "type": 0, "unlisted": true },
            { "item_type": 0, "id": 353380, "success": 1, "name": "Steam Link", "appid": 353380,
              "type": 6 },
            { "item_type": 0, "id": 2138330, "success": 1,
              "name": "Cyberpunk 2077: Phantom Liberty", "appid": 2138330, "type": 4,
              "related_items": { "parent_appid": 1091500 } },
            { "item_type": 0, "id": 5641790, "success": 1, "name": "Corebreaker: The Sphere Demo",
              "appid": 5641790, "type": 1 },
            { "item_type": 0, "id": 1145360, "success": 1, "name": "Hades", "appid": 1145360,
              "type": 0 },
            { "item_type": 0, "id": 1206340, "success": 1, "name": "Hades Original Soundtrack",
              "appid": 1206340, "type": 11 },
            { "item_type": 0, "id": 431960, "success": 1, "name": "Wallpaper Engine",
              "appid": 431960, "type": 6 },
            { "item_type": 0, "id": 999999999, "success": 2 }
        ]}})
    }

    #[test]
    fn store_items_give_the_kinds() {
        let infos = parse_app_infos(&store_items_fixture());
        assert_eq!(infos.len(), 8);
        assert_eq!(infos[&1675200].kind, AppType::Hardware);
        assert_eq!(infos[&1675180].kind, AppType::Game);
        assert_eq!(infos[&2138330].kind, AppType::Dlc);
        assert_eq!(infos[&5641790].kind, AppType::Demo);
        assert_eq!(infos[&1206340].kind, AppType::Music);
        assert_eq!(infos[&431960].kind, AppType::Software);
        assert!(!infos.contains_key(&999999999));
        assert!(parse_app_infos(&json!({ "response": {} })).is_empty());
        assert!(parse_app_infos(&json!([])).is_empty());
    }

    #[test]
    fn sexual_content_is_told_from_a_few_scenes() {
        // answers recorded in December 2026 (trimmed), with the first tags only
        let json = json!({ "response": { "store_items": [
            { "appid": 292030, "success": 1, "name": "The Witcher 3", "content_descriptorids": [1, 5],
              "tags": [{ "tagid": 6650, "weight": 900 }, { "tagid": 12095, "weight": 700 }] },
            { "appid": 1086940, "success": 1, "name": "Baldur's Gate 3",
              "content_descriptorids": [1, 2, 5], "tags": [{ "tagid": 12095, "weight": 900 }] },
            { "appid": 339800, "success": 1, "name": "HuniePop", "content_descriptorids": [1, 3, 5, 4] },
            { "appid": 860910, "success": 1, "name": "Hentai 3018", "content_descriptorids": [1, 4, 5] },
            { "appid": 1406990, "success": 1, "name": "NEKOPARA Vol. 4",
              "tags": [{ "tagid": 12095, "weight": 900 }, { "tagid": 9130, "weight": 800 }] },
            { "appid": 367520, "success": 1, "name": "Hollow Knight" }
        ]}});
        let mut sexual: Vec<i64> = parse_app_infos(&json)
            .into_iter()
            .filter(|(_, info)| info.sexual)
            .map(|(appid, _)| appid)
            .collect();
        sexual.sort_unstable();
        assert_eq!(sexual, [339800, 860910, 1406990]);
    }

    #[test]
    fn dlcs_are_described_in_one_answer() {
        let json = json!({ "response": { "store_items": [
            { "item_type": 0, "id": 2, "success": 1, "name": "Hades Original Soundtrack",
              "appid": 2, "type": 11 },
            { "item_type": 0, "id": 1, "success": 1, "name": "Hades: Blood Price", "appid": 1,
              "type": 4, "release": { "steam_release_date": 1_718_928_000 },
              "assets": { "asset_url_format": "steam/apps/1/${FILENAME}?t=17", "header": "a1/header.jpg" } },
            { "item_type": 0, "id": 3, "success": 2 },
            { "item_type": 0, "id": 4, "success": 1, "appid": 4, "type": 4 }
        ]}});
        assert_eq!(
            parse_dlcs(&json, &[1, 2, 3, 4]),
            [
                DlcInfo {
                    appid: 1,
                    title: "Hades: Blood Price".into(),
                    release_date: Some("2024-06-21".into()),
                    header: Some(
                        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1/a1/header.jpg?t=17"
                            .into()
                    ),
                    extra: false,
                },
                DlcInfo {
                    appid: 2,
                    title: "Hades Original Soundtrack".into(),
                    release_date: None,
                    header: Some(header_url(2)),
                    extra: true,
                },
            ]
        );
        assert!(parse_dlcs(&Value::Null, &[1]).is_empty());
    }

    #[test]
    fn search_page_lists_the_applications_only() {
        // answer recorded in December 2026 (trimmed)
        let json = json!({ "desc": "", "items": [
            { "name": "Football Manager 27", "logo": "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/4530370/3d06aef381c925bb6c091f13be44dd294b205a72/capsule_sm_120.jpg?t=1796173149" },
            { "name": "Total War: Medieval II - Definitive Edition", "logo": "https://shared.fastly.steamstatic.com/store_item_assets/steam/subs/460/capsule_sm_120.jpg?t=1769130741" },
            { "name": "The Simpsons™: Hit &amp; Run", "logo": "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/215690/capsule_sm_120.jpg?t=1763418965" },
            { "name": "No picture" }
        ]});
        let page = parse_list(&json).unwrap();
        assert_eq!(page.results, 4);
        let found: Vec<_> = page
            .games
            .iter()
            .map(|game| (game.source_id, game.title.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (4530370, "Football Manager 27"),
                (215690, "The Simpsons™: Hit & Run")
            ]
        );
        assert_eq!(page.games[1].landscape, Some(header_url(215690)));
        assert_eq!(parse_list(&json!({ "desc": "" })).unwrap().results, 0);
        assert!(parse_list(&json!("<html>")).is_err());
    }

    #[test]
    fn companies_come_with_their_part_in_the_games() {
        let json = json!({ "response": { "store_items": [
            { "appid": 1, "success": 1, "name": "ELDEN RING", "basic_info": {
                "publishers": [{ "name": "FromSoftware, Inc. (Japan)", "creator_clan_account_id": 5 },
                               { "name": "Bandai Namco Entertainment" }],
                "developers": [{ "name": "FromSoftware, Inc." }] } },
            { "appid": 2, "success": 1, "name": "Sekiro", "basic_info": {
                "publishers": [{ "name": "Activision" }],
                "developers": [{ "name": "FromSoftware, Inc." }, { "name": " " }] } },
            { "appid": 3, "success": 1, "name": "No company" },
            { "appid": 4, "success": 2 }
        ]}});
        assert_eq!(
            matching_companies("from software", &json),
            [
                Company {
                    name: "FromSoftware, Inc.".into(),
                    publisher: true,
                    developer: true,
                },
                Company {
                    name: "FromSoftware, Inc. (Japan)".into(),
                    publisher: true,
                    developer: false,
                },
            ]
        );
        assert!(matching_companies("ubisoft", &json).is_empty());
    }

    fn infos_of(json: &Value) -> HashMap<i64, Option<AppInfo>> {
        parse_app_infos(json)
            .into_iter()
            .map(|(appid, info)| (appid, Some(info)))
            .collect()
    }

    #[test]
    fn steam_deck_is_not_shown_in_featured_sections() {
        let json = json!({
            "top_sellers": { "id": "cat_topsellers", "items": [
                { "id": 1675200, "type": 0, "name": "Steam Deck", "windows_available": true },
                { "id": 1675180, "type": 0, "name": "Steam Deck Deposit" },
                { "id": 1145360, "type": 0, "name": "Hades", "windows_available": true },
                { "id": 431960, "type": 0, "name": "Wallpaper Engine" },
                { "id": 2138330, "type": 0, "name": "Cyberpunk 2077: Phantom Liberty" }
            ]}
        });
        let mut sections = parse_featured(&json).unwrap();
        assert_eq!(sections[0].items.len(), 5);
        let infos = infos_of(&store_items_fixture());
        crate::service::retain_games(&mut sections[0].items, &infos, SexualContent::Hidden);
        let titles: Vec<_> = sections[0].items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Hades"]);
    }

    #[test]
    fn soundtrack_is_not_shown_in_search_results() {
        let json = json!({
            "total": 2,
            "items": [
                { "type": "app", "name": "Hades", "id": 1145360, "platforms": { "windows": true } },
                { "type": "app", "name": "Hades Original Soundtrack", "id": 1206340,
                  "platforms": { "windows": true } }
            ]
        });
        let mut results = parse_search(&json).unwrap();
        assert_eq!(results.len(), 2);
        crate::service::retain_games(
            &mut results,
            &infos_of(&store_items_fixture()),
            SexualContent::Hidden,
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].source_id, 1145360);
        // Without an answer from the store, the name gives it away.
        let mut results = parse_search(&json).unwrap();
        crate::service::retain_games(&mut results, &HashMap::new(), SexualContent::Hidden);
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn details_tell_whether_the_product_is_a_game() {
        let details = parse_details(&details_fixture(), 620).unwrap();
        assert!(details.is_game);
        assert_eq!(details.app_type, Some(AppType::Game));
        let json = json!({ "1675200": { "success": true, "data": {
            "type": "hardware", "name": "Steam Deck", "steam_appid": 1675200
        }}});
        let deck = parse_details(&json, 1675200).unwrap();
        assert!(!deck.is_game);
        assert_eq!(deck.app_type, Some(AppType::Hardware));
        let json = json!({ "1206340": { "success": true, "data": {
            "type": "music", "name": "Hades Original Soundtrack", "dlc": [1]
        }}});
        assert!(!parse_details(&json, 1206340).unwrap().is_game);
    }
}
