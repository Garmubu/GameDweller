//! Metadata models shared with the interface.

use gd_core::games::{GameImages, NewGame};

use crate::app_types::AppType;
use serde::{Deserialize, Serialize};

/// Language of the metadata (descriptions, genres, dates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MetadataLanguage {
    #[default]
    English,
    French,
    Spanish,
    Italian,
    German,
}

impl MetadataLanguage {
    /// Value of the Steam Store `l` parameter.
    pub fn steam_language(self) -> &'static str {
        match self {
            MetadataLanguage::English => "english",
            MetadataLanguage::French => "french",
            MetadataLanguage::Spanish => "spanish",
            MetadataLanguage::Italian => "italian",
            MetadataLanguage::German => "german",
        }
    }

    /// Value of the Steam Store `cc` (country) parameter.
    pub fn steam_country(self) -> &'static str {
        match self {
            MetadataLanguage::English => "US",
            MetadataLanguage::French => "FR",
            MetadataLanguage::Spanish => "ES",
            MetadataLanguage::Italian => "IT",
            MetadataLanguage::German => "DE",
        }
    }

    /// Code used in the cache keys.
    pub fn code(self) -> &'static str {
        match self {
            MetadataLanguage::English => "en",
            MetadataLanguage::French => "fr",
            MetadataLanguage::Spanish => "es",
            MetadataLanguage::Italian => "it",
            MetadataLanguage::German => "de",
        }
    }
}

/// Where a game comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSource {
    Steam,
    Igdb,
}

/// Short description of a game, as shown in search results and featured sections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSummary {
    pub source: GameSource,
    /// Steam application id or IGDB id, depending on `source`.
    pub source_id: i64,
    pub title: String,
    pub cover: Option<String>,
    pub cover_fallback: Option<String>,
    /// Image of the landscape cards (see `GameImages::landscape`).
    #[serde(default)]
    pub landscape: Option<String>,
    pub release_date: Option<String>,
    /// Identifier of the game in the library, if it was already added.
    #[serde(default)]
    pub library_id: Option<i64>,
}

/// Full description of a game, as shown in the details panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetails {
    pub source: GameSource,
    pub source_id: i64,
    pub steam_appid: Option<i64>,
    pub igdb_id: Option<i64>,
    pub title: String,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub release_date_label: Option<String>,
    pub coming_soon: bool,
    pub genres: Vec<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub images: GameImages,
    /// Steam application ids of the DLCs.
    pub dlc_appids: Vec<i64>,
    #[serde(default)]
    pub library_id: Option<i64>,
    /// Kind given by the Steam Store.
    #[serde(default)]
    pub app_type: Option<AppType>,
    /// Whether the product is a game (hardware, software, soundtracks… are not).
    #[serde(default = "is_true")]
    pub is_game: bool,
}

fn is_true() -> bool {
    true
}

impl GameDetails {
    /// Data used to add the game to the library.
    pub fn to_new_game(&self) -> NewGame {
        NewGame {
            steam_appid: self.steam_appid,
            igdb_id: self.igdb_id,
            title: self.title.clone(),
            description: self.description.clone(),
            release_date: self.release_date.clone(),
            release_date_label: self.release_date_label.clone(),
            genres: self.genres.clone(),
            images: self.images.clone(),
            coming_soon: self.coming_soon,
        }
    }
}

/// A Steam Store highlight section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturedSection {
    /// `new_releases`, `top_sellers` or `coming_soon`.
    pub id: String,
    pub items: Vec<GameSummary>,
}

/// Highlights of the Discover page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturedResponse {
    pub sections: Vec<FeaturedSection>,
    /// The data comes from the cache because the Steam Store is unreachable.
    pub stale: bool,
}

/// A downloadable content of a game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlcInfo {
    pub appid: i64,
    pub title: String,
    /// ISO date.
    pub release_date: Option<String>,
    pub header: Option<String>,
    /// Soundtrack, artbook…: nothing that the game uses.
    pub extra: bool,
}

/// State of the optional IGDB source for a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "message")]
pub enum SourceState {
    /// The source answered.
    Ok,
    /// The source is not configured (no key).
    Disabled,
    /// The source failed; results come from other sources or from the cache.
    Error(String),
}

/// Result of a game search.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<GameSummary>,
    /// Publishers and studios found, for a search by company.
    pub companies: Vec<String>,
    pub steam: SourceState,
    pub igdb: SourceState,
    /// At least one source answered from an expired cache entry.
    pub stale: bool,
    /// Games left out because of their sexual content.
    pub hidden: usize,
}

/// Value fetched from a source or from the cache.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched<T> {
    pub value: T,
    /// `true` when the value comes from an expired cache entry because the source failed.
    pub stale: bool,
}

impl<T> Fetched<T> {
    pub fn map<U>(self, change: impl FnOnce(T) -> U) -> Fetched<U> {
        Fetched {
            value: change(self.value),
            stale: self.stale,
        }
    }
}
