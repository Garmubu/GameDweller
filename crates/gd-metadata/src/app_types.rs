//! Kind of a Steam application: only real games are shown (no hardware, software,
//! soundtrack, video, demo or DLC presented as a game).

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Kind of a Steam application, as returned by the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppType {
    Game,
    Demo,
    Mod,
    Movie,
    Dlc,
    Guide,
    Software,
    Video,
    Series,
    Episode,
    Hardware,
    Music,
    Beta,
    Tool,
    Advertising,
    Other,
}

impl AppType {
    /// From the numeric `type` of `IStoreBrowseService/GetItems` (`EStoreAppType`).
    pub fn from_store_type(value: i64) -> Self {
        match value {
            0 => AppType::Game,
            1 => AppType::Demo,
            2 => AppType::Mod,
            3 => AppType::Movie,
            4 => AppType::Dlc,
            5 => AppType::Guide,
            6 => AppType::Software,
            7 => AppType::Video,
            8 => AppType::Series,
            9 => AppType::Episode,
            10 => AppType::Hardware,
            11 => AppType::Music,
            12 => AppType::Beta,
            13 => AppType::Tool,
            14 => AppType::Advertising,
            _ => AppType::Other,
        }
    }

    /// From the textual `type` of `appdetails` (`game`, `dlc`, `hardware`…).
    pub fn from_details_type(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "game" => AppType::Game,
            "demo" => AppType::Demo,
            "mod" => AppType::Mod,
            "movie" => AppType::Movie,
            "dlc" => AppType::Dlc,
            "guide" => AppType::Guide,
            "software" | "application" => AppType::Software,
            "video" => AppType::Video,
            "series" => AppType::Series,
            "episode" => AppType::Episode,
            "hardware" => AppType::Hardware,
            "music" => AppType::Music,
            "beta" => AppType::Beta,
            "tool" => AppType::Tool,
            "advertising" => AppType::Advertising,
            _ => AppType::Other,
        }
    }
}

/// What the store says of an application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub kind: AppType,
    /// Sexual content is what the game is about (see [`is_sexual`]).
    pub sexual: bool,
}

/// Whether the games with sexual content are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SexualContent {
    Hidden,
    Shown,
}

/// Content descriptors of the store: "Adult Only Sexual Content" and "Frequent Nudity or Sexual
/// Content". "Some Nudity or Sexual Content" (1) is not one of them: The Witcher 3, Cyberpunk
/// 2077 and Baldur's Gate 3 have it.
const SEXUAL_DESCRIPTORS: [i64; 2] = [3, 4];

/// Tag "Hentai": many games that carry it declare no sexual content.
const HENTAI_TAG: i64 = 9130;

/// Tags read for each application. Further down the list, "Hentai" is a joke of the players
/// (CARRION has it in twentieth place).
pub const TAGS_READ: i64 = 15;

/// Whether sexual content is what a game is about, from its descriptors and its main tags.
pub fn is_sexual(descriptors: &[i64], tags: &[i64]) -> bool {
    SEXUAL_DESCRIPTORS
        .iter()
        .any(|descriptor| descriptors.contains(descriptor))
        || tags.contains(&HENTAI_TAG)
}

/// Application ids listed in `data/not-games.txt`.
fn not_games() -> &'static HashSet<i64> {
    static IDS: OnceLock<HashSet<i64>> = OnceLock::new();
    IDS.get_or_init(|| {
        include_str!("../data/not-games.txt")
            .lines()
            .filter_map(|line| line.split('#').next())
            .filter_map(|id| id.trim().parse().ok())
            .collect()
    })
}

/// Whether `appid` is a known Valve product that is not a game (Steam Deck, Valve Index…).
pub fn is_known_non_game(appid: i64) -> bool {
    not_games().contains(&appid)
}

/// Product names that are not games, used when the store did not give the kind.
const NON_GAME_PHRASES: &[&[&str]] = &[
    &["steam", "deck"],
    &["steam", "machine"],
    &["steam", "frame"],
    &["steam", "controller"],
    &["steam", "link"],
    &["valve", "index"],
];

/// Words that mark a product that is not a game.
const NON_GAME_WORDS: &[&str] = &[
    "controller",
    "controllers",
    "soundtrack",
    "soundtracks",
    "ost",
    "artbook",
];

/// Words that announce a sexual content, used when the store did not describe the game.
const SEXUAL_WORDS: &[&str] = &["hentai", "nsfw", "porn", "sex"];

fn words(title: &str) -> Vec<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether the name alone announces a sexual content.
pub fn is_sexual_name(title: &str) -> bool {
    words(title)
        .iter()
        .any(|word| SEXUAL_WORDS.contains(&word.as_str()))
}

/// Whether the name alone shows a product that is not a game (hardware, soundtrack, art book).
pub fn is_non_game_name(title: &str) -> bool {
    let words = words(title);
    if words
        .iter()
        .any(|word| NON_GAME_WORDS.contains(&word.as_str()))
    {
        return true;
    }
    if words
        .windows(2)
        .any(|pair| pair[0] == "art" && pair[1] == "book")
    {
        return true;
    }
    NON_GAME_PHRASES.iter().any(|phrase| {
        words
            .windows(phrase.len())
            .any(|window| window.iter().zip(phrase.iter()).all(|(a, b)| a == b))
    })
}

/// Whether an application is shown as a game: the kind given by the store decides, the name
/// is only used when the kind is unknown, and the known Valve products are always excluded.
pub fn is_game(appid: i64, title: &str, kind: Option<AppType>) -> bool {
    if is_known_non_game(appid) {
        return false;
    }
    match kind {
        Some(kind) => kind == AppType::Game,
        None => !is_non_game_name(title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_types_are_mapped() {
        assert_eq!(AppType::from_store_type(0), AppType::Game);
        assert_eq!(AppType::from_store_type(4), AppType::Dlc);
        assert_eq!(AppType::from_store_type(10), AppType::Hardware);
        assert_eq!(AppType::from_store_type(11), AppType::Music);
        assert_eq!(AppType::from_store_type(99), AppType::Other);
        assert_eq!(AppType::from_details_type("Game"), AppType::Game);
        assert_eq!(AppType::from_details_type("hardware"), AppType::Hardware);
        assert_eq!(AppType::from_details_type(""), AppType::Other);
    }

    #[test]
    fn valve_hardware_is_never_a_game() {
        // The Steam Deck deposit is returned with the "game" type by the store.
        assert!(!is_game(
            1_675_180,
            "Steam Deck Deposit",
            Some(AppType::Game)
        ));
        assert!(!is_game(1_675_200, "Steam Deck", None));
        assert!(is_known_non_game(1_059_530));
        assert!(!is_known_non_game(620));
    }

    #[test]
    fn name_rules_apply_when_the_kind_is_unknown() {
        assert!(!is_game(1, "Steam Machine", None));
        assert!(!is_game(2, "Hades Original Soundtrack", None));
        assert!(!is_game(3, "Celeste - OST", None));
        assert!(!is_game(4, "Hollow Knight Art Book", None));
        assert!(!is_game(5, "Wireless Controller", None));
        assert!(is_game(6, "Portal 2", None));
        assert!(is_game(7, "Ghostrunner", None));
        assert!(is_game(8, "The Host", None));
        // The kind given by the store wins over the name.
        assert!(is_game(9, "Mind Controller", Some(AppType::Game)));
        assert!(!is_game(10, "Wallpaper Engine", Some(AppType::Software)));
    }
}
