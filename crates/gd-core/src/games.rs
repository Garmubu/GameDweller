//! Games of the library.

use std::collections::HashMap;

use gd_common::text::fold_letter;
use serde::{Deserialize, Serialize};
use sqlx::{QueryBuilder, Sqlite};

use crate::db::Database;
use crate::error::{CoreError, CoreResult};
use crate::time::now_ms;

/// Life cycle of a game in the library.
///
/// `Wanted → Searching → Downloading → ToAnalyze → Tested → Installed`, with `Error`
/// possible at every step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameStatus {
    Wanted,
    Searching,
    Downloading,
    ToAnalyze,
    Tested,
    Installed,
    Error,
}

impl GameStatus {
    pub const ALL: [GameStatus; 7] = [
        GameStatus::Wanted,
        GameStatus::Searching,
        GameStatus::Downloading,
        GameStatus::ToAnalyze,
        GameStatus::Tested,
        GameStatus::Installed,
        GameStatus::Error,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GameStatus::Wanted => "wanted",
            GameStatus::Searching => "searching",
            GameStatus::Downloading => "downloading",
            GameStatus::ToAnalyze => "to_analyze",
            GameStatus::Tested => "tested",
            GameStatus::Installed => "installed",
            GameStatus::Error => "error",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
    }
}

/// Availability of a game added to the library before its release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseState {
    /// Not released yet: the torrent search is disabled.
    Upcoming,
    /// Released since it was added: the user is invited to start the search.
    Released,
}

impl ReleaseState {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseState::Upcoming => "upcoming",
            ReleaseState::Released => "released",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "upcoming" => Some(ReleaseState::Upcoming),
            "released" => Some(ReleaseState::Released),
            _ => None,
        }
    }
}

/// A screenshot (thumbnail and full size URLs).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    pub thumbnail: String,
    pub full: String,
}

/// Artwork URLs of a game. Every image is optional: the interface falls back gracefully.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameImages {
    /// Vertical cover (Steam library style, 600×900).
    pub cover: Option<String>,
    /// Image used when the cover is missing (usually a horizontal capsule).
    pub cover_fallback: Option<String>,
    /// Large background banner.
    pub hero: Option<String>,
    /// Transparent logo drawn over the hero banner.
    pub logo: Option<String>,
    /// Horizontal header image.
    pub header: Option<String>,
    /// Image of the landscape game cards (Steam header 460 × 215, IGDB artwork or
    /// screenshot). Missing: the cover is shown on a blurred copy of itself.
    pub landscape: Option<String>,
    pub screenshots: Vec<Screenshot>,
}

/// State of the installation folder of a game, shown in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallFlags {
    /// The folder was not found by the last analysis of the games folder.
    pub missing: bool,
    /// Several executables are possible: the user has to choose.
    pub needs_executable: bool,
    /// Found by the analysis of the games folder: never tested by GameDweller.
    pub found_by_scan: bool,
    /// A newer version was found, that the user did not leave aside.
    pub update_available: bool,
}

/// A game of the library.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: i64,
    pub steam_appid: Option<i64>,
    pub igdb_id: Option<i64>,
    pub title: String,
    pub slug: String,
    pub description: Option<String>,
    /// ISO date (YYYY-MM-DD) when known.
    pub release_date: Option<String>,
    /// Release date as displayed by the metadata source.
    pub release_date_label: Option<String>,
    pub genres: Vec<String>,
    pub images: GameImages,
    pub status: GameStatus,
    pub status_detail: Option<String>,
    /// Set for a game added before its release.
    pub release_state: Option<ReleaseState>,
    /// Set for an installed game.
    pub install: Option<InstallFlags>,
    /// Set when the removal of the game from the computer is incomplete.
    pub removal: Option<RemovalLeft>,
    pub added_at: i64,
    pub updated_at: i64,
}

/// What an incomplete removal of a game from the computer left: the game stays in the
/// library, so that nothing on the disk stops being followed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemovalLeft {
    /// Files that could not be deleted (the first ones).
    pub files: Vec<String>,
    pub file_count: usize,
    /// Torrents that the client could not remove and whose files are not known locally.
    pub torrents: Vec<String>,
}

impl RemovalLeft {
    pub fn is_empty(&self) -> bool {
        self.file_count == 0 && self.torrents.is_empty()
    }
}

#[derive(sqlx::FromRow)]
struct GameRow {
    id: i64,
    steam_appid: Option<i64>,
    igdb_id: Option<i64>,
    title: String,
    slug: String,
    description: Option<String>,
    release_date: Option<String>,
    release_date_label: Option<String>,
    genres: String,
    images: String,
    status: String,
    status_detail: Option<String>,
    release_state: Option<String>,
    install_origin: Option<String>,
    install_missing: Option<bool>,
    install_no_executable: Option<bool>,
    update_available: bool,
    removal: Option<String>,
    added_at: i64,
    updated_at: i64,
}

impl From<GameRow> for Game {
    fn from(row: GameRow) -> Self {
        Self {
            id: row.id,
            steam_appid: row.steam_appid,
            igdb_id: row.igdb_id,
            title: row.title,
            slug: row.slug,
            description: row.description,
            release_date: row.release_date,
            release_date_label: row.release_date_label,
            genres: serde_json::from_str(&row.genres).unwrap_or_default(),
            images: serde_json::from_str(&row.images).unwrap_or_default(),
            status: GameStatus::parse(&row.status).unwrap_or(GameStatus::Error),
            status_detail: row.status_detail,
            release_state: row.release_state.as_deref().and_then(ReleaseState::parse),
            install: row.install_origin.map(|origin| InstallFlags {
                missing: row.install_missing.unwrap_or(false),
                needs_executable: row.install_no_executable.unwrap_or(false),
                found_by_scan: origin == "scan",
                update_available: row.update_available,
            }),
            removal: row
                .removal
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok()),
            added_at: row.added_at,
            updated_at: row.updated_at,
        }
    }
}

/// Condition of the games that have an update to propose.
macro_rules! has_update {
    () => {
        "EXISTS (SELECT 1 FROM game_updates u WHERE u.game_id = games.id AND u.ignored = 0)"
    };
}

const GAME_COLUMNS: &str = concat!(
    "id, steam_appid, igdb_id, title, slug, description, release_date, release_date_label, \
     genres, images, status, status_detail, release_state, \
     (SELECT i.origin FROM installations i WHERE i.game_id = games.id) AS install_origin, \
     (SELECT i.missing FROM installations i WHERE i.game_id = games.id) AS install_missing, \
     (SELECT i.executable IS NULL FROM installations i WHERE i.game_id = games.id) \
     AS install_no_executable, ",
    has_update!(),
    " AS update_available, removal, added_at, updated_at"
);

/// Data of a game to add to the library.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewGame {
    pub steam_appid: Option<i64>,
    pub igdb_id: Option<i64>,
    pub title: String,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub release_date_label: Option<String>,
    pub genres: Vec<String>,
    pub images: GameImages,
    /// The game is announced but not released yet.
    pub coming_soon: bool,
}

/// Sort key of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Title,
    AddedAt,
    ReleaseDate,
    Status,
}

/// Library query: sort and filters.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryQuery {
    pub sort: SortField,
    pub descending: bool,
    pub status: Option<GameStatus>,
    pub genre: Option<String>,
    pub search: Option<String>,
    /// Only the installed games that have an update.
    pub updates_only: bool,
}

/// URL-friendly identifier derived from a title.
pub fn slugify(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    let mut dash = false;
    for c in title.chars().flat_map(fold_letter) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "game".to_owned()
    } else {
        slug
    }
}

/// Adds a game. Fails with [`CoreError::AlreadyExists`] if the game is already in the library.
pub async fn insert(db: &Database, game: &NewGame) -> CoreResult<Game> {
    let title = game.title.trim();
    if title.is_empty() {
        return Err(CoreError::Invalid("a game needs a title".into()));
    }
    if game.steam_appid.is_none() && game.igdb_id.is_none() {
        return Err(CoreError::Invalid(
            "a game needs a Steam or IGDB identifier".into(),
        ));
    }
    if let Some(existing) = find_existing(db, game.steam_appid, game.igdb_id).await? {
        return Err(CoreError::AlreadyExists(format!(
            "game #{} ({})",
            existing.id, existing.title
        )));
    }
    let now = now_ms();
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO games (steam_appid, igdb_id, title, slug, description, release_date, \
         release_date_label, genres, images, status, release_state, added_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'wanted', ?10, ?11, ?11) RETURNING id",
    )
    .bind(game.steam_appid)
    .bind(game.igdb_id)
    .bind(title)
    .bind(slugify(title))
    .bind(&game.description)
    .bind(&game.release_date)
    .bind(&game.release_date_label)
    .bind(serde_json::to_string(&game.genres)?)
    .bind(serde_json::to_string(&game.images)?)
    .bind(game.coming_soon.then_some(ReleaseState::Upcoming.as_str()))
    .bind(now)
    .fetch_one(db.pool())
    .await?;
    get(db, id).await
}

async fn find_existing(
    db: &Database,
    steam_appid: Option<i64>,
    igdb_id: Option<i64>,
) -> CoreResult<Option<Game>> {
    if let Some(appid) = steam_appid
        && let Some(game) = find_by_steam_appid(db, appid).await?
    {
        return Ok(Some(game));
    }
    if let Some(id) = igdb_id {
        return find_by_igdb_id(db, id).await;
    }
    Ok(None)
}

pub async fn get(db: &Database, id: i64) -> CoreResult<Game> {
    let row: Option<GameRow> =
        sqlx::query_as(&format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"))
            .bind(id)
            .fetch_optional(db.pool())
            .await?;
    row.map(Game::from)
        .ok_or_else(|| CoreError::NotFound(format!("game #{id}")))
}

pub async fn find_by_steam_appid(db: &Database, appid: i64) -> CoreResult<Option<Game>> {
    let row: Option<GameRow> = sqlx::query_as(&format!(
        "SELECT {GAME_COLUMNS} FROM games WHERE steam_appid = ?1"
    ))
    .bind(appid)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(Game::from))
}

pub async fn find_by_igdb_id(db: &Database, igdb_id: i64) -> CoreResult<Option<Game>> {
    let row: Option<GameRow> = sqlx::query_as(&format!(
        "SELECT {GAME_COLUMNS} FROM games WHERE igdb_id = ?1"
    ))
    .bind(igdb_id)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(Game::from))
}

/// Lists the library with sort and filters.
pub async fn list(db: &Database, query: &LibraryQuery) -> CoreResult<Vec<Game>> {
    let mut sql: QueryBuilder<'_, Sqlite> =
        QueryBuilder::new(format!("SELECT {GAME_COLUMNS} FROM games WHERE 1 = 1"));
    if let Some(status) = query.status {
        sql.push(" AND status = ").push_bind(status.as_str());
    }
    if query.updates_only {
        sql.push(" AND EXISTS (SELECT 1 FROM installations i WHERE i.game_id = games.id) AND ")
            .push(has_update!());
    }
    if let Some(genre) = query.genre.as_deref().filter(|g| !g.is_empty()) {
        sql.push(" AND EXISTS (SELECT 1 FROM json_each(games.genres) WHERE json_each.value = ")
            .push_bind(genre.to_owned())
            .push(")");
    }
    if let Some(search) = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sql.push(" AND title LIKE ")
            .push_bind(format!("%{}%", escape_like(search)))
            .push(" ESCAPE '\\'");
    }
    let direction = if query.descending { "DESC" } else { "ASC" };
    let order = match query.sort {
        SortField::Title => format!("title COLLATE NOCASE {direction}"),
        SortField::AddedAt => format!("added_at {direction}"),
        SortField::ReleaseDate => {
            format!("release_date IS NULL, release_date {direction}, title COLLATE NOCASE ASC")
        }
        SortField::Status => format!(
            "CASE status WHEN 'wanted' THEN 0 WHEN 'searching' THEN 1 WHEN 'downloading' THEN 2 \
             WHEN 'to_analyze' THEN 3 WHEN 'tested' THEN 4 WHEN 'installed' THEN 5 ELSE 6 END \
             {direction}, title COLLATE NOCASE ASC"
        ),
    };
    sql.push(" ORDER BY ").push(order);
    let rows: Vec<GameRow> = sql.build_query_as().fetch_all(db.pool()).await?;
    Ok(rows.into_iter().map(Game::from).collect())
}

fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Records what an incomplete removal from the computer left, or clears it (`None`).
pub async fn set_removal(db: &Database, id: i64, left: Option<&RemovalLeft>) -> CoreResult<()> {
    let text = left.map(serde_json::to_string).transpose()?;
    let result = sqlx::query("UPDATE games SET removal = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(text)
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("game #{id}")));
    }
    Ok(())
}

/// Updates the status of a game. `detail` explains an error status.
pub async fn set_status(
    db: &Database,
    id: i64,
    status: GameStatus,
    detail: Option<&str>,
) -> CoreResult<()> {
    let result = sqlx::query(
        "UPDATE games SET status = ?1, status_detail = ?2, updated_at = ?3 WHERE id = ?4",
    )
    .bind(status.as_str())
    .bind(detail)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("game #{id}")));
    }
    Ok(())
}

/// Updates the status of a game from what happens to one of its downloads (transfer,
/// analysis, test). A game that has an installation stays as it is: its updates and DLC are
/// followed apart. Returns whether the status was changed.
pub async fn set_transfer_status(
    db: &Database,
    id: i64,
    status: GameStatus,
    detail: Option<&str>,
) -> CoreResult<bool> {
    let result = sqlx::query(
        "UPDATE games SET status = ?1, status_detail = ?2, updated_at = ?3 WHERE id = ?4 \
         AND NOT EXISTS (SELECT 1 FROM installations i WHERE i.game_id = games.id)",
    )
    .bind(status.as_str())
    .bind(detail)
    .bind(now_ms())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Refreshes the metadata of a game, keeping its status. A game waiting for its release
/// becomes [`ReleaseState::Released`] once the source no longer announces it as coming soon.
pub async fn update_metadata(db: &Database, id: i64, game: &NewGame) -> CoreResult<Game> {
    sqlx::query(
        "UPDATE games SET title = ?1, description = ?2, release_date = ?3, \
         release_date_label = ?4, genres = ?5, images = ?6, updated_at = ?7, \
         release_state = CASE WHEN ?9 THEN release_state \
             WHEN release_state = 'upcoming' THEN 'released' ELSE release_state END \
         WHERE id = ?8",
    )
    .bind(game.title.trim())
    .bind(&game.description)
    .bind(&game.release_date)
    .bind(&game.release_date_label)
    .bind(serde_json::to_string(&game.genres)?)
    .bind(serde_json::to_string(&game.images)?)
    .bind(now_ms())
    .bind(id)
    .bind(game.coming_soon)
    .execute(db.pool())
    .await?;
    get(db, id).await
}

/// Sets or clears the release state of a game.
pub async fn set_release_state(
    db: &Database,
    id: i64,
    state: Option<ReleaseState>,
) -> CoreResult<()> {
    let result = sqlx::query("UPDATE games SET release_state = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(state.map(ReleaseState::as_str))
        .bind(now_ms())
        .bind(id)
        .execute(db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("game #{id}")));
    }
    Ok(())
}

/// Games waiting for their release.
pub async fn list_upcoming(db: &Database) -> CoreResult<Vec<Game>> {
    let rows: Vec<GameRow> = sqlx::query_as(&format!(
        "SELECT {GAME_COLUMNS} FROM games WHERE release_state = 'upcoming' ORDER BY id"
    ))
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(Game::from).collect())
}

/// Removes a game and everything attached to it (releases, downloads, reports).
/// Gives a landscape image to the games of the Steam Store that have none (added before
/// version 0.2.3), built from their application id by `url`, without any request. Returns
/// the number of games updated.
pub async fn fill_landscapes(db: &Database, url: impl Fn(i64) -> String) -> CoreResult<usize> {
    let rows: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT id, steam_appid, images FROM games WHERE steam_appid IS NOT NULL")
            .fetch_all(db.pool())
            .await?;
    let mut updated = 0;
    for (id, appid, images) in rows {
        let Ok(mut images) = serde_json::from_str::<GameImages>(&images) else {
            continue;
        };
        if images.landscape.is_some() {
            continue;
        }
        images.landscape = Some(url(appid));
        sqlx::query("UPDATE games SET images = ?1 WHERE id = ?2")
            .bind(serde_json::to_string(&images)?)
            .bind(id)
            .execute(db.pool())
            .await?;
        updated += 1;
    }
    Ok(updated)
}

pub async fn delete(db: &Database, id: i64) -> CoreResult<()> {
    let result = sqlx::query("DELETE FROM games WHERE id = ?1")
        .bind(id)
        .execute(db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(CoreError::NotFound(format!("game #{id}")));
    }
    Ok(())
}

/// Distinct genres present in the library, sorted.
pub async fn genres(db: &Database) -> CoreResult<Vec<String>> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT json_each.value FROM games, json_each(games.genres) \
         ORDER BY json_each.value COLLATE NOCASE",
    )
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(|(genre,)| genre).collect())
}

/// Identifiers of the library, keyed by Steam application id and IGDB id. Used to mark
/// search results that are already in the library.
#[derive(Debug, Clone, Default)]
pub struct LibraryIndex {
    pub by_steam_appid: HashMap<i64, i64>,
    pub by_igdb_id: HashMap<i64, i64>,
}

pub async fn index(db: &Database) -> CoreResult<LibraryIndex> {
    let rows: Vec<(i64, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT id, steam_appid, igdb_id FROM games")
            .fetch_all(db.pool())
            .await?;
    let mut index = LibraryIndex::default();
    for (id, steam_appid, igdb_id) in rows {
        if let Some(appid) = steam_appid {
            index.by_steam_appid.insert(appid, id);
        }
        if let Some(igdb) = igdb_id {
            index.by_igdb_id.insert(igdb, id);
        }
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_game(title: &str, appid: i64, genres: &[&str]) -> NewGame {
        NewGame {
            steam_appid: Some(appid),
            title: title.into(),
            genres: genres.iter().map(|g| (*g).to_owned()).collect(),
            ..NewGame::default()
        }
    }

    #[test]
    fn slugify_folds_accents_and_punctuation() {
        assert_eq!(
            slugify("Half-Life 2: Episode One"),
            "half-life-2-episode-one"
        );
        assert_eq!(slugify("Pokémon Légendes"), "pokemon-legendes");
        assert_eq!(slugify("  Œuvre & Co  "), "oeuvre-co");
        assert_eq!(slugify("!!!"), "game");
    }

    #[test]
    fn status_round_trip() {
        for status in GameStatus::ALL {
            assert_eq!(GameStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(GameStatus::parse("nope"), None);
    }

    #[tokio::test]
    async fn insert_get_and_reject_duplicates() {
        let db = Database::in_memory().await.unwrap();
        let game = insert(&db, &new_game("Portal 2", 620, &["Action"]))
            .await
            .unwrap();
        assert_eq!(game.status, GameStatus::Wanted);
        assert_eq!(game.slug, "portal-2");
        assert_eq!(get(&db, game.id).await.unwrap(), game);
        let duplicate = insert(&db, &new_game("Portal 2", 620, &[])).await;
        assert!(matches!(duplicate, Err(CoreError::AlreadyExists(_))));
    }

    #[tokio::test]
    async fn steam_games_get_a_landscape_image() {
        let db = Database::in_memory().await.unwrap();
        let portal = insert(&db, &new_game("Portal 2", 620, &[])).await.unwrap();
        let mut hades = new_game("Hades", 1_145_360, &[]);
        hades.images.landscape = Some("https://kept/header.jpg".into());
        let hades = insert(&db, &hades).await.unwrap();
        let igdb = insert(
            &db,
            &NewGame {
                igdb_id: Some(7),
                title: "IGDB only".into(),
                ..NewGame::default()
            },
        )
        .await
        .unwrap();
        let url = |appid: i64| format!("https://cdn/{appid}/header.jpg");
        assert_eq!(fill_landscapes(&db, url).await.unwrap(), 1);
        assert_eq!(
            get(&db, portal.id)
                .await
                .unwrap()
                .images
                .landscape
                .as_deref(),
            Some("https://cdn/620/header.jpg")
        );
        assert_eq!(
            get(&db, hades.id)
                .await
                .unwrap()
                .images
                .landscape
                .as_deref(),
            Some("https://kept/header.jpg")
        );
        assert_eq!(get(&db, igdb.id).await.unwrap().images.landscape, None);
        // Nothing left to fill.
        assert_eq!(fill_landscapes(&db, url).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn upcoming_game_becomes_released() {
        let db = Database::in_memory().await.unwrap();
        let announced = NewGame {
            coming_soon: true,
            ..new_game("Future Game", 42, &[])
        };
        let game = insert(&db, &announced).await.unwrap();
        assert_eq!(game.release_state, Some(ReleaseState::Upcoming));
        let other = insert(&db, &new_game("Portal 2", 620, &[])).await.unwrap();
        assert_eq!(other.release_state, None);
        assert_eq!(
            list_upcoming(&db).await.unwrap(),
            std::slice::from_ref(&game)
        );

        // Still announced: nothing changes.
        let same = update_metadata(&db, game.id, &announced).await.unwrap();
        assert_eq!(same.release_state, Some(ReleaseState::Upcoming));
        // Released: waiting for the user to start the search.
        let released = NewGame {
            release_date: Some("2026-12-01".into()),
            ..new_game("Future Game", 42, &[])
        };
        let game = update_metadata(&db, game.id, &released).await.unwrap();
        assert_eq!(game.release_state, Some(ReleaseState::Released));
        assert_eq!(game.release_date.as_deref(), Some("2026-12-01"));
        assert!(list_upcoming(&db).await.unwrap().is_empty());
        let other = update_metadata(&db, other.id, &new_game("Portal 2", 620, &[]))
            .await
            .unwrap();
        assert_eq!(other.release_state, None);

        set_release_state(&db, game.id, None).await.unwrap();
        assert_eq!(get(&db, game.id).await.unwrap().release_state, None);
        assert!(matches!(
            set_release_state(&db, 999, None).await,
            Err(CoreError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn insert_requires_identifier_and_title() {
        let db = Database::in_memory().await.unwrap();
        let no_id = NewGame {
            title: "X".into(),
            ..NewGame::default()
        };
        assert!(matches!(
            insert(&db, &no_id).await,
            Err(CoreError::Invalid(_))
        ));
        assert!(matches!(
            insert(&db, &new_game("  ", 1, &[])).await,
            Err(CoreError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn list_sorts_and_filters() {
        let db = Database::in_memory().await.unwrap();
        let b = insert(
            &db,
            &new_game("Braid", 26800, &["Indépendant", "Réflexion"]),
        )
        .await
        .unwrap();
        let a = insert(&db, &new_game("Antichamber", 219890, &["Réflexion"]))
            .await
            .unwrap();
        let c = insert(&db, &new_game("Celeste", 504230, &["Action"]))
            .await
            .unwrap();
        set_status(&db, c.id, GameStatus::Installed, None)
            .await
            .unwrap();

        let titles = |games: Vec<Game>| games.into_iter().map(|g| g.title).collect::<Vec<_>>();

        let by_title = list(&db, &LibraryQuery::default()).await.unwrap();
        assert_eq!(titles(by_title), ["Antichamber", "Braid", "Celeste"]);

        let desc = list(
            &db,
            &LibraryQuery {
                descending: true,
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(titles(desc), ["Celeste", "Braid", "Antichamber"]);

        let puzzle = list(
            &db,
            &LibraryQuery {
                genre: Some("Réflexion".into()),
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(titles(puzzle), ["Antichamber", "Braid"]);

        let installed = list(
            &db,
            &LibraryQuery {
                status: Some(GameStatus::Installed),
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(titles(installed), ["Celeste"]);

        let search = list(
            &db,
            &LibraryQuery {
                search: Some("rai".into()),
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(titles(search), ["Braid"]);

        let by_status = list(
            &db,
            &LibraryQuery {
                sort: SortField::Status,
                descending: true,
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_status[0].id, c.id);

        let by_added = list(
            &db,
            &LibraryQuery {
                sort: SortField::AddedAt,
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(by_added[0].id, b.id);
        assert_eq!(by_added[1].id, a.id);
    }

    #[tokio::test]
    async fn release_date_sort_puts_unknown_last() {
        let db = Database::in_memory().await.unwrap();
        let mut old = new_game("Old", 1, &[]);
        old.release_date = Some("2001-05-01".into());
        let mut recent = new_game("Recent", 2, &[]);
        recent.release_date = Some("2024-02-10".into());
        let unknown = new_game("Unknown", 3, &[]);
        for game in [&unknown, &recent, &old] {
            insert(&db, game).await.unwrap();
        }
        let games = list(
            &db,
            &LibraryQuery {
                sort: SortField::ReleaseDate,
                ..LibraryQuery::default()
            },
        )
        .await
        .unwrap();
        let titles: Vec<_> = games.into_iter().map(|g| g.title).collect();
        assert_eq!(titles, ["Old", "Recent", "Unknown"]);
    }

    #[tokio::test]
    async fn genres_index_status_and_delete() {
        let db = Database::in_memory().await.unwrap();
        let game = insert(&db, &new_game("Braid", 26800, &["Réflexion", "Action"]))
            .await
            .unwrap();
        assert_eq!(genres(&db).await.unwrap(), ["Action", "Réflexion"]);
        let library_index = index(&db).await.unwrap();
        assert_eq!(library_index.by_steam_appid.get(&26800), Some(&game.id));

        set_status(&db, game.id, GameStatus::Error, Some("disk full"))
            .await
            .unwrap();
        let updated = get(&db, game.id).await.unwrap();
        assert_eq!(updated.status, GameStatus::Error);
        assert_eq!(updated.status_detail.as_deref(), Some("disk full"));
        assert_eq!(updated.removal, None);

        let left = RemovalLeft {
            files: vec![r"D:\Jeux\Braid\braid.exe".into()],
            file_count: 1,
            torrents: vec!["Braid-GRP".into()],
        };
        set_removal(&db, game.id, Some(&left)).await.unwrap();
        assert_eq!(get(&db, game.id).await.unwrap().removal, Some(left));
        set_removal(&db, game.id, None).await.unwrap();
        assert_eq!(get(&db, game.id).await.unwrap().removal, None);

        delete(&db, game.id).await.unwrap();
        assert!(matches!(
            get(&db, game.id).await,
            Err(CoreError::NotFound(_))
        ));
        assert!(matches!(
            delete(&db, game.id).await,
            Err(CoreError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn update_metadata_keeps_status() {
        let db = Database::in_memory().await.unwrap();
        let game = insert(&db, &new_game("Braid", 26800, &[])).await.unwrap();
        set_status(&db, game.id, GameStatus::Tested, None)
            .await
            .unwrap();
        let mut refreshed = new_game("Braid (2008)", 26800, &["Indépendant"]);
        refreshed.description = Some("Puzzle platformer".into());
        let updated = update_metadata(&db, game.id, &refreshed).await.unwrap();
        assert_eq!(updated.title, "Braid (2008)");
        assert_eq!(updated.status, GameStatus::Tested);
        assert_eq!(updated.genres, ["Indépendant"]);
    }
}
