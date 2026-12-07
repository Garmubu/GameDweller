//! Relevance of a release for a game: similarity between the game title and the title part
//! of the release name. Used to flag and hide false positives of a search.

/// Below this score a result is considered unrelated to the game.
pub const LOW_RELEVANCE: f64 = 0.6;

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

fn roman_to_number(word: &str) -> Option<&'static str> {
    Some(match word {
        "ii" => "2",
        "iii" => "3",
        "iv" => "4",
        "v" => "5",
        "vi" => "6",
        "vii" => "7",
        "viii" => "8",
        "ix" => "9",
        "x" => "10",
        "xi" => "11",
        "xii" => "12",
        "xiii" => "13",
        _ => return None,
    })
}

/// Normalized words of a title: lower case, accents folded, apostrophes removed, other
/// punctuation as separators, Roman numerals as digits, `&` as `and`, `the` dropped.
pub fn title_words(title: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(title.len());
    for c in title.chars() {
        let c = fold(c.to_lowercase().next().unwrap_or(c));
        if c.is_alphanumeric() {
            cleaned.push(c);
        } else if c == '\'' || c == '’' || c == '®' || c == '™' {
            // "Baldur's" → "baldurs"
        } else if c == '&' {
            cleaned.push_str(" and ");
        } else {
            cleaned.push(' ');
        }
    }
    cleaned
        .split_whitespace()
        .filter(|word| *word != "the")
        .map(|word| roman_to_number(word).map_or_else(|| word.to_owned(), str::to_owned))
        .collect()
}

/// Similarity between a game title and a release title, from 0 (unrelated) to 1.
///
/// Same as [`release_relevance`] without the release year of the game.
pub fn relevance(game_title: &str, release_title: &str) -> f64 {
    release_relevance(game_title, None, release_title, release_title)
}

/// Relevance of a release for a game, from 0 (another product) to 1 (the game itself).
///
/// The title part of the release must start with the name of the game: its full title, its
/// main title (`Title: Subtitle` → `Title`), its title without a brand prefix
/// (`Tom Clancy's Rainbow Six Siege` → `Rainbow Six Siege`), its initials (`GTA V`) or its
/// subtitle alone. The words that follow may only be edition, packaging or technical words
/// (`Deluxe Edition`, `GOTY`, `Repack`…). Otherwise the release names another product and
/// scores below [`LOW_RELEVANCE`]: a DLC or a soundtrack of another game that contains the
/// title (`Rift of the NecroDancer Undertale Music Pack`), another game of the series
/// (`Call of Duty Black Ops` for `Call of Duty`), a sequel (`Hades 2` for `Hades`), a game of
/// the same name released another year (when the year is known on both sides).
///
/// `release_title` is the title part of the release name; `full_name` is the whole name,
/// read for years. Alternative titles separated by ` / ` are tried one by one.
pub fn release_relevance(
    game_title: &str,
    game_year: Option<i32>,
    release_title: &str,
    full_name: &str,
) -> f64 {
    let game = strip_article(title_words(game_title));
    if game.is_empty() {
        return 0.0;
    }
    let candidates = candidates(game_title, &game);
    let mut best = 0.0f64;
    let whole = std::iter::once(release_title);
    for alternative in whole.chain(release_title.split(['/', '|'])) {
        let release = strip_leading_tags(strip_article(title_words(alternative)));
        if release.is_empty() {
            continue;
        }
        best = best.max(title_score(&game, &candidates, &release, game_year));
    }
    if let Some(year) = game_year {
        // a number of the title ("Cyberpunk 2077") is not a release year
        let years: Vec<i32> = release_years(full_name)
            .into_iter()
            .filter(|other| !game.contains(&other.to_string()))
            .collect();
        if !years.is_empty() && years.iter().all(|other| (other - year).abs() > 1) {
            best = best.min(OTHER_YEAR);
        }
    }
    best
}

/// Another game of the same name (different release year).
const OTHER_YEAR: f64 = 0.35;
/// Another number after the title: sequel or other episode.
const OTHER_NUMBER: f64 = 0.3;
/// A DLC, soundtrack or other add-on named after the game.
const ADD_ON: f64 = 0.4;
/// The title goes on with other words: another game of a series, a DLC…
const LONGER_TITLE: f64 = 0.45;
/// Only part of the subtitle: another game of the series (`Black Ops` for `Black Ops III`).
const PARTIAL_SUBTITLE: f64 = 0.4;
/// The release does not start with the game: at most this score.
const NOT_AT_START: f64 = 0.5;

/// Words that may follow the title without naming another product.
const NEUTRAL_WORDS: &[&str] = &[
    "edition",
    "editions",
    "deluxe",
    "goty",
    "game",
    "of",
    "year",
    "complete",
    "ultimate",
    "gold",
    "premium",
    "definitive",
    "enhanced",
    "digital",
    "standard",
    "collectors",
    "collector",
    "special",
    "anniversary",
    "launch",
    "day",
    "one",
    "directors",
    "director",
    "cut",
    "legendary",
    "full",
    "final",
    "update",
    "patch",
    "hotfix",
    "crackfix",
    "build",
    "version",
    "ver",
];

/// Technical tags: ignored after the title and before it.
const TAG_WORDS: &[&str] = &[
    "pc",
    "win",
    "windows",
    "x64",
    "x86",
    "64bit",
    "32bit",
    "win64",
    "win32",
    "gog",
    "steam",
    "epic",
    "rip",
    "steamrip",
    "repack",
    "repacked",
    "portable",
    "crack",
    "cracked",
    "multi",
    "proper",
    "internal",
    "readnfo",
    "iso",
    "setup",
    "license",
    "licence",
    "lic",
    "linux",
    "fitgirl",
    "dodi",
    "elamigos",
    "kaos",
    "xatab",
    "codex",
    "plaza",
    "skidrow",
    "tenoke",
    "rune",
    "empress",
    "flt",
    "razor1911",
    "hoodlum",
    "p2p",
    "goldberg",
    "tinyiso",
    "chronos",
];

/// After these words the rest of the name is not part of the title.
const STOP_WORDS: &[&str] = &["by", "from", "incl", "including", "with", "plus", "от"];

/// Words of add-ons named after a game.
const ADD_ON_WORDS: &[&str] = &[
    "dlc",
    "dlcs",
    "soundtrack",
    "soundtracks",
    "ost",
    "artbook",
    "music",
    "pack",
    "expansion",
    "season",
    "pass",
    "costume",
    "costumes",
    "skin",
    "skins",
    "outfit",
    "outfits",
    "bonus",
    "content",
    "upgrade",
    "wallpapers",
];

const ARTICLES: &[&str] = &["a", "an"];

fn strip_article(mut words: Vec<String>) -> Vec<String> {
    if words.len() > 1 && ARTICLES.contains(&words[0].as_str()) {
        words.remove(0);
    }
    words
}

fn strip_leading_tags(words: Vec<String>) -> Vec<String> {
    let skip = words
        .iter()
        .take_while(|word| TAG_WORDS.contains(&word.as_str()))
        .count();
    if skip == words.len() {
        return words;
    }
    words.into_iter().skip(skip).collect()
}

/// A way the game may be named at the start of a release, with its weight.
struct Candidate {
    words: Vec<String>,
    weight: f64,
    /// Words of the subtitle left out of this name (main title only).
    subtitle: Vec<String>,
}

fn candidates(game_title: &str, game: &[String]) -> Vec<Candidate> {
    let mut list = vec![Candidate {
        words: game.to_vec(),
        weight: 1.0,
        subtitle: Vec::new(),
    }];
    if let Some((main, subtitle)) = split_subtitle(game_title) {
        let main_words = strip_article(title_words(main));
        let subtitle_words = strip_article(title_words(subtitle));
        if !main_words.is_empty() && main_words.len() < game.len() {
            list.push(Candidate {
                words: main_words,
                weight: 0.95,
                subtitle: subtitle_words.clone(),
            });
        }
        if !subtitle_words.is_empty() && !subtitle_words.iter().all(|w| is_number(w)) {
            list.push(Candidate {
                words: subtitle_words,
                weight: 0.85,
                subtitle: Vec::new(),
            });
        }
    }
    // Brand prefix: "Tom Clancy's …", "Sid Meier's …", "Marvel's …".
    for skip in 1..=2usize {
        if game.len() >= skip + 2 && game[skip - 1].ends_with('s') && game[skip - 1].len() > 3 {
            list.push(Candidate {
                words: game[skip..].to_vec(),
                weight: 0.9,
                subtitle: Vec::new(),
            });
        }
    }
    // Initials: "Grand Theft Auto V" → "gta 5".
    let letters: Vec<&String> = game.iter().take_while(|w| !is_number(w)).collect();
    if letters.len() >= 3 && letters.iter().all(|w| w.chars().all(char::is_alphabetic)) {
        let mut words: Vec<String> =
            vec![letters.iter().filter_map(|w| w.chars().next()).collect()];
        words.extend(game[letters.len()..].iter().cloned());
        list.push(Candidate {
            words,
            weight: 0.9,
            subtitle: Vec::new(),
        });
    }
    list
}

/// Part of a title before its subtitle and the subtitle (`Title: Subtitle`, `Title - Subtitle`).
fn split_subtitle(title: &str) -> Option<(&str, &str)> {
    let (start, separator) = [":", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator).map(|index| (index, *separator)))
        .min_by_key(|(index, _)| *index)?;
    let main = title[..start].trim();
    let subtitle = title[start + separator.len()..].trim();
    (!main.is_empty()).then_some((main, subtitle))
}

fn title_score(
    game: &[String],
    candidates: &[Candidate],
    release: &[String],
    game_year: Option<i32>,
) -> f64 {
    let mut best: Option<f64> = None;
    for candidate in candidates {
        if !release.starts_with(&candidate.words) {
            continue;
        }
        let rest = &release[candidate.words.len()..];
        let value = candidate.weight * rest_score(rest, game, candidate, game_year);
        best = Some(best.map_or(value, |b: f64| b.max(value)));
    }
    best.unwrap_or_else(|| score(game, release).min(NOT_AT_START))
}

/// What the words after the name of the game say: 1 when they only describe the edition.
fn rest_score(
    rest: &[String],
    game: &[String],
    candidate: &Candidate,
    game_year: Option<i32>,
) -> f64 {
    let mut subtitle_used = 0usize;
    for word in rest {
        let word = word.as_str();
        if STOP_WORDS.contains(&word) {
            break;
        }
        if candidate.subtitle.iter().any(|w| w == word) {
            subtitle_used += 1;
            continue;
        }
        if game.iter().any(|w| w == word)
            || NEUTRAL_WORDS.contains(&word)
            || TAG_WORDS.contains(&word)
        {
            continue;
        }
        if is_year(word) {
            match (game_year, word.parse::<i32>()) {
                (Some(year), Ok(other)) if (other - year).abs() > 1 => return OTHER_YEAR,
                _ => continue,
            }
        }
        if is_number(word) {
            return OTHER_NUMBER;
        }
        if ADD_ON_WORDS.contains(&word) {
            return ADD_ON;
        }
        return LONGER_TITLE;
    }
    let subtitle_words = candidate.subtitle.len();
    if subtitle_used > 0 && subtitle_used < subtitle_words {
        return PARTIAL_SUBTITLE;
    }
    1.0
}

/// Release years written in a name: four-digit numbers between 1970 and 2100 that are not
/// part of a date (`2024.05.01`) or a version.
pub fn release_years(name: &str) -> Vec<i32> {
    let chars: Vec<char> = name.chars().collect();
    let mut years = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i - start != 4 {
            continue;
        }
        let before = start.checked_sub(1).map(|p| chars[p]);
        let before2 = start.checked_sub(2).map(|p| chars[p]);
        if before.is_some_and(char::is_alphanumeric)
            || (matches!(before, Some('.' | '-')) && before2.is_some_and(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let after = chars.get(i).copied();
        let next = chars.get(i + 1).copied();
        if after.is_some_and(char::is_alphanumeric)
            || (matches!(after, Some('.' | '-')) && next.is_some_and(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let text: String = chars[start..i].iter().collect();
        if let Ok(year) = text.parse::<i32>()
            && (1970..=2100).contains(&year)
        {
            years.push(year);
        }
    }
    years
}

/// Year of a `YYYY-MM-DD` (or `YYYY`) date.
pub fn year_of(date: &str) -> Option<i32> {
    date.get(..4)?
        .parse()
        .ok()
        .filter(|year| (1970..=2100).contains(year))
}

fn is_number(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

fn is_year(word: &str) -> bool {
    word.len() == 4
        && word
            .parse::<u32>()
            .is_ok_and(|year| (1970..=2100).contains(&year))
}

fn score(game: &[String], release: &[String]) -> f64 {
    if game.is_empty() || release.is_empty() {
        return 0.0;
    }
    let mut remaining: Vec<&String> = release.iter().collect();
    let mut matched = 0usize;
    for word in game {
        if let Some(index) = remaining.iter().position(|candidate| *candidate == word) {
            remaining.swap_remove(index);
            matched += 1;
        }
    }
    let recall = matched as f64 / game.len() as f64;
    let precision = matched as f64 / release.len() as f64;
    let mut value = (0.75 * recall + 0.25 * precision).min(1.0);

    let game_numbers: Vec<&String> = game.iter().filter(|w| is_number(w)).collect();
    let missing_number = game_numbers.iter().any(|n| !release.contains(n));
    let extra_number = release
        .iter()
        .filter(|w| is_number(w) && !is_year(w))
        .any(|n| !game.contains(n));
    if missing_number || extra_number {
        value *= 0.5;
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn related(game: &str, release: &str) -> bool {
        relevance(game, release) >= LOW_RELEVANCE
    }

    #[test]
    fn normalizes_titles() {
        assert_eq!(title_words("Baldur's Gate III"), ["baldurs", "gate", "3"]);
        assert_eq!(
            title_words("The Witcher® 3: Wild Hunt"),
            ["witcher", "3", "wild", "hunt"]
        );
        assert_eq!(title_words("Half-Life 2"), ["half", "life", "2"]);
        assert_eq!(title_words("Pokémon Légendes"), ["pokemon", "legendes"]);
        assert_eq!(title_words("Ratchet & Clank"), ["ratchet", "and", "clank"]);
    }

    #[test]
    fn identical_titles_score_one() {
        assert!(close(relevance("Elden Ring", "Elden Ring"), 1.0));
        assert!(close(relevance("Baldur's Gate 3", "Baldurs Gate III"), 1.0));
        assert!(close(relevance("Undertale", "UNDERTALE"), 1.0));
    }

    #[test]
    fn editions_and_tags_keep_the_game() {
        assert!(close(
            relevance("Cyberpunk 2077", "Cyberpunk 2077 Ultimate Edition"),
            1.0
        ));
        assert!(close(
            relevance("Call of Duty", "Call of Duty Deluxe Edition"),
            1.0
        ));
        assert!(close(
            relevance("Fallout 4", "Fallout 4 Game of the Year Edition"),
            1.0
        ));
        assert!(close(relevance("Undertale", "GOG Undertale"), 1.0));
        assert!(related("Undertale", "Undertale by Igruha"));
        assert!(related("Game Name", "Game Name 2023"));
    }

    #[test]
    fn add_ons_of_another_game_are_unrelated() {
        // The music pack of Rift of the NecroDancer is not Undertale.
        assert!(!related(
            "Undertale",
            "Rift of the NecroDancer - Undertale Music Pack"
        ));
        assert!(!related("Undertale", "Undertale Soundtrack"));
        assert!(!related("Cyberpunk 2077", "Cyberpunk 2077 Phantom Liberty"));
    }

    #[test]
    fn other_games_of_a_series_are_unrelated() {
        assert!(!related("Call of Duty", "Call of Duty Black Ops III"));
        assert!(!related("Call of Duty", "Call of Duty Modern Warfare 2"));
        assert!(!related(
            "Call of Duty: Black Ops III",
            "Call of Duty Black Ops"
        ));
        assert!(!related(
            "Call of Duty: Black Ops",
            "Call of Duty Black Ops III"
        ));
        assert!(!related(
            "Call of Duty: Black Ops",
            "Call of Duty Black Ops Cold War"
        ));
        assert!(related(
            "Call of Duty: Black Ops III",
            "Call of Duty Black Ops 3"
        ));
        assert!(!related("DOOM", "DOOM Eternal"));
        assert!(!related("DOOM", "DOOM 3"));
        assert!(!related("Hades", "Hades II"));
        assert!(!related("Hades II", "Hades"));
        assert!(!related("Portal 2", "Portal Knights"));
        assert!(!related("Elden Ring", "Dark Souls Remastered"));
        assert!(!related(
            "Microsoft Flight Simulator 2020",
            "Microsoft Flight Simulator 2024"
        ));
        assert!(relevance("Hades", "") == 0.0);
    }

    #[test]
    fn shorter_names_of_the_game_are_accepted() {
        assert!(related("The Witcher 3: Wild Hunt", "Witcher 3 GOTY"));
        assert!(close(
            relevance(
                "The Witcher 3: Wild Hunt",
                "The Witcher 3 Wild Hunt Complete Edition"
            ),
            1.0
        ));
        assert!(related(
            "Tom Clancy's Rainbow Six Siege",
            "Rainbow Six Siege"
        ));
        assert!(related("Sid Meier's Civilization VI", "Civilization VI"));
        assert!(related("Grand Theft Auto V", "GTA V"));
        assert!(related("The Elder Scrolls V: Skyrim", "Skyrim"));
        assert!(related("A Plague Tale: Innocence", "Plague Tale Innocence"));
    }

    #[test]
    fn alternative_titles_are_tried() {
        assert!(related("Undertale", "Андертейл / Undertale"));
        assert!(close(relevance("Fate/Stay Night", "Fate/Stay Night"), 1.0));
    }

    #[test]
    fn release_years_tell_games_of_the_same_name_apart() {
        let prey = |name: &str| release_relevance("Prey", Some(2017), "Prey", name);
        assert!(prey("Prey (2006) PC") < LOW_RELEVANCE);
        assert!(prey("Prey (2017) PC") >= LOW_RELEVANCE);
        assert!(prey("Prey v1.0") >= LOW_RELEVANCE);
        let cyberpunk = release_relevance(
            "Cyberpunk 2077",
            Some(2020),
            "Cyberpunk 2077: Ultimate Edition",
            "Cyberpunk 2077: Ultimate Edition v2.12 + All DLCs [FitGirl Repack]",
        );
        assert!(close(cyberpunk, 1.0), "{cyberpunk}");
        assert!(related("Undertale", "Undertale License"));
        // a date in a version is not a release year
        assert!(prey("Prey Update 2024.05.01") >= LOW_RELEVANCE);
        assert_eq!(release_years("Prey.2006.PC-GROUP"), [2006]);
        assert!(release_years("Game v2023.10.05").is_empty());
        assert_eq!(year_of("2017-05-05"), Some(2017));
        assert_eq!(year_of(""), None);
    }

    #[test]
    fn subtitles_are_split() {
        assert_eq!(
            split_subtitle("The Witcher 3: Wild Hunt"),
            Some(("The Witcher 3", "Wild Hunt"))
        );
        assert_eq!(
            split_subtitle("Star Wars - Knights of the Old Republic"),
            Some(("Star Wars", "Knights of the Old Republic"))
        );
        assert_eq!(split_subtitle("Portal 2"), None);
    }
}
