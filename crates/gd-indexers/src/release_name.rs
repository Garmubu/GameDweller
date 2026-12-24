//! Release name analysis.
//!
//! Release titles published on indexers follow loose conventions
//! (`Game.Name.v1.4.2.MULTi8-GROUP`, `Game Name (Build 12345) [FitGirl Repack]`…). This
//! module extracts the information shown in the manual search table: version, build,
//! languages, release type, group and included DLCs. It never fails: unknown parts are
//! simply left empty.

use serde::{Deserialize, Serialize};

use crate::dlc::DlcMatch;

/// Kind of content of a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseType {
    /// Complete game (scene or retail release).
    #[default]
    Full,
    /// Complete game, repackaged (compressed installer).
    Repack,
    /// Update or patch only: requires the base game.
    UpdateOnly,
    /// DLC only: requires the base game.
    DlcOnly,
}

impl ReleaseType {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseType::Full => "full",
            ReleaseType::Repack => "repack",
            ReleaseType::UpdateOnly => "update_only",
            ReleaseType::DlcOnly => "dlc_only",
        }
    }
}

/// Information extracted from a release title.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedRelease {
    /// Title part of the release name, cleaned (used to compute the relevance).
    pub title: String,
    /// Version such as `1.4.2` (without the leading `v`).
    pub version: Option<String>,
    /// Version the release updates from (`Update.v1.2.to.v1.3`).
    #[serde(default)]
    pub from_version: Option<String>,
    /// Number of an update without version (`Update.3`).
    #[serde(default)]
    pub update_number: Option<u32>,
    /// Build number.
    pub build: Option<String>,
    /// Language codes (`MULTI`, `FR`, `EN`…). `MULTI` may be followed by a count (`MULTI13`).
    pub languages: Vec<String>,
    pub release_type: ReleaseType,
    /// Release group or repacker.
    pub group: Option<String>,
    /// The release mentions included DLCs.
    pub dlc_included: bool,
    /// The name lists what comes with the game (`incl.`, `+`).
    #[serde(skip)]
    pub lists_contents: bool,
    /// DLC of the game the release is named after ([`crate::dlc::find_dlc`]).
    #[serde(default)]
    pub dlc: Option<DlcMatch>,
    /// The title says that the archive is protected by a password (`[Password]`).
    #[serde(default)]
    pub password_protected: bool,
}

/// Repackers that publish compressed installers.
const REPACKERS: &[&str] = &[
    "fitgirl",
    "dodi",
    "elamigos",
    "kaos",
    "xatab",
    "chovka",
    "darck",
    "masquerade",
    "corepack",
    "decepticon",
    "tinyrepacks",
    "r.g. mechanics",
    "rg mechanics",
    "mechanics",
    "gog-games",
];

/// Language keywords and the code they map to.
const LANGUAGES: &[(&str, &str)] = &[
    ("multi", "MULTI"),
    ("french", "FR"),
    ("truefrench", "FR"),
    ("vf", "FR"),
    ("vff", "FR"),
    ("vfq", "FR"),
    ("fr", "FR"),
    ("english", "EN"),
    ("eng", "EN"),
    ("en", "EN"),
    ("german", "DE"),
    ("deutsch", "DE"),
    ("ger", "DE"),
    ("deu", "DE"),
    ("de", "DE"),
    ("spanish", "ES"),
    ("spa", "ES"),
    ("esp", "ES"),
    ("espanol", "ES"),
    ("castellano", "ES"),
    ("es", "ES"),
    ("italian", "IT"),
    ("ita", "IT"),
    ("italiano", "IT"),
    ("it", "IT"),
    ("russian", "RU"),
    ("rus", "RU"),
    ("ru", "RU"),
    ("polish", "PL"),
    ("pol", "PL"),
    ("pl", "PL"),
    ("japanese", "JA"),
    ("jap", "JA"),
    ("jp", "JA"),
    ("chinese", "ZH"),
    ("chs", "ZH"),
    ("cht", "ZH"),
    ("korean", "KO"),
    ("kor", "KO"),
    ("portuguese", "PT"),
    ("ptbr", "PT"),
    ("pt", "PT"),
];

/// Short language codes are ambiguous in titles ("It Takes Two"): they only count when
/// written in capitals or inside brackets.
fn is_short_code(keyword: &str) -> bool {
    keyword.len() <= 3 && keyword != "multi"
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    /// The token comes from a `[…]`, `(…)` or `{…}` group.
    bracketed: bool,
}

impl Token {
    fn lower(&self) -> String {
        self.text.to_lowercase()
    }
}

/// Splits a release name into tokens. Dots and underscores are separators, except between
/// two digits (`1.4.2`) so that versions stay whole.
fn tokenize(input: &str) -> (Vec<Token>, Option<String>) {
    let mut tokens = Vec::new();
    let mut brackets = Vec::new();
    let mut main = String::new();
    let mut depth_content = String::new();
    let mut closing: Option<char> = None;
    for c in input.chars() {
        match (closing, c) {
            (None, '[') => closing = Some(']'),
            (None, '(') => closing = Some(')'),
            (None, '{') => closing = Some('}'),
            (Some(end), c) if c == end => {
                brackets.push(std::mem::take(&mut depth_content));
                closing = None;
                main.push(' ');
            }
            (Some(_), c) => depth_content.push(c),
            (None, c) => main.push(c),
        }
    }
    if !depth_content.is_empty() {
        main.push_str(&depth_content);
    }

    // Scene group: trailing "-GROUP" of the main part.
    let trimmed = main.trim_end();
    let mut group = None;
    let mut body = trimmed.to_owned();
    if let Some(index) = trimmed.rfind('-') {
        let suffix = &trimmed[index + 1..];
        let before = trimmed[..index].chars().last();
        if suffix.len() >= 2
            && suffix.len() <= 24
            && suffix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            && before.is_some_and(|c| !c.is_whitespace())
            && suffix.chars().any(|c| c.is_ascii_alphabetic())
        {
            group = Some(suffix.to_owned());
            body = trimmed[..index].to_owned();
        }
    }

    for word in split_words(&body) {
        tokens.push(Token {
            text: word,
            bracketed: false,
        });
    }
    for content in brackets {
        for word in split_words(&content) {
            tokens.push(Token {
                text: word,
                bracketed: true,
            });
        }
    }
    (tokens, group)
}

fn split_words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let separator = match c {
            ' ' | '\t' | '_' | ',' | '|' => true,
            '.' => {
                let prev = i.checked_sub(1).and_then(|p| chars.get(p));
                let next = chars.get(i + 1);
                !(prev.is_some_and(char::is_ascii_digit) && next.is_some_and(char::is_ascii_digit))
            }
            _ => false,
        };
        if separator {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// `v1.4.2` → `1.4.2`; `V2` → `2`.
fn version_from_v_token(token: &str) -> Option<String> {
    let rest = token.strip_prefix(['v', 'V'])?;
    let first = rest.chars().next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let valid = rest
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then(|| rest.trim_end_matches('.').to_owned())
}

/// Words between the two versions of an update (`v1.2 to v1.3`).
const VERSION_RANGE_WORDS: [&str; 4] = ["to", "-", "->", "→"];

/// Digits of the number of an update, longer ones are builds or dates.
const MAX_UPDATE_DIGITS: usize = 3;

/// `20231205`: a version in the form of a date.
fn is_date_version(token: &str) -> bool {
    token.len() == 8
        && token.chars().all(|c| c.is_ascii_digit())
        && (token.starts_with("19") || token.starts_with("20"))
}

fn is_dotted_number(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// Words of a release title announcing a password-protected archive.
const PASSWORD_WORDS: [&str; 5] = [
    "password",
    "passworded",
    "passwort",
    "contraseña",
    "contrasena",
];

/// Phrases of several words announcing a password-protected archive.
const PASSWORD_PHRASES: [&str; 3] = ["pw protected", "pwd protected", "mot de passe"];

/// Whether a release title announces a password-protected archive.
fn mentions_password(name: &str) -> bool {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let joined = format!(" {} ", words.join(" "));
    words
        .iter()
        .any(|word| PASSWORD_WORDS.contains(&word.as_str()))
        || PASSWORD_PHRASES
            .iter()
            .any(|phrase| joined.contains(&format!(" {phrase} ")))
}

/// Analyses a release title.
pub fn parse_release_name(name: &str) -> ParsedRelease {
    let (tokens, mut group) = tokenize(name);
    let mut parsed = ParsedRelease::default();
    let mut title_words: Vec<String> = Vec::new();
    let mut title_done = false;

    // Token of the first "update" and of the first "incl": what comes first is what the
    // release is, the rest is what it also holds.
    let mut update_at = None;
    let mut inclusion_at = None;
    let mut has_dlc = false;
    let mut has_repack = false;

    let lowers: Vec<String> = tokens.iter().map(Token::lower).collect();
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let lower = &lowers[i];
        let next = lowers.get(i + 1).map(String::as_str);
        let previous = i
            .checked_sub(1)
            .and_then(|p| lowers.get(p))
            .map(String::as_str);
        let mut marker = true;

        if let Some((from, to)) = token
            .text
            .split_once("-v")
            .or_else(|| token.text.split_once("-V"))
            && let Some(from) = version_from_v_token(from)
            && let Some(to) = version_from_v_token(&format!("v{to}"))
        {
            // `v1.2-v1.3`
            parsed.from_version = Some(from);
            parsed.version = Some(to);
        } else if let Some(version) = version_from_v_token(&token.text)
            .or_else(|| is_dotted_number(lower).then(|| token.text.clone()))
            .filter(|_| previous.is_some_and(|word| VERSION_RANGE_WORDS.contains(&word)))
            .filter(|_| parsed.version.is_some())
        {
            // `v1.2 to v1.3`, `1.2 to 1.3`
            parsed.from_version = parsed.version.replace(version);
        } else if let Some(version) = version_from_v_token(&token.text) {
            if previous == Some("from") {
                parsed.from_version.get_or_insert(version);
            } else {
                parsed.version.get_or_insert(version);
            }
        } else if let Some(number) = lower
            .parse::<u32>()
            .ok()
            .filter(|_| lower.len() <= MAX_UPDATE_DIGITS)
            .filter(|_| matches!(previous, Some("update" | "patch" | "hotfix")))
        {
            parsed.update_number.get_or_insert(number);
        } else if is_date_version(lower) && matches!(previous, Some("update" | "patch" | "hotfix"))
        {
            parsed.version.get_or_insert(token.text.clone());
        } else if lower == "build" || lower == "b" {
            if let Some(number) = tokens
                .get(i + 1)
                .filter(|t| t.text.chars().all(|c| c.is_ascii_digit()))
            {
                parsed.build.get_or_insert(number.text.clone());
                i += 1;
            } else {
                marker = lower == "build";
            }
        } else if let Some(number) = lower
            .strip_prefix("build")
            .or_else(|| lower.strip_prefix('b').filter(|n| n.len() >= 4))
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            parsed.build.get_or_insert(number.to_owned());
        } else if (lower == "version" || lower == "ver") && next.is_some_and(is_dotted_number) {
            if let Some(next_token) = tokens.get(i + 1) {
                parsed.version.get_or_insert(next_token.text.clone());
            }
            i += 1;
        } else if is_dotted_number(lower)
            && (lower.matches('.').count() >= 2
                || matches!(previous, Some("update" | "patch" | "hotfix"))
                || title_done)
        {
            parsed.version.get_or_insert(token.text.clone());
        } else if token.bracketed && lower.len() >= 5 && lower.chars().all(|c| c.is_ascii_digit()) {
            // GOG installers: "(12345)" is the build number.
            parsed.build.get_or_insert(token.text.clone());
        } else if let Some(language) = language_code(token) {
            if !parsed.languages.contains(&language) {
                parsed.languages.push(language);
            }
        } else if matches!(lower.as_str(), "update" | "patch" | "hotfix" | "crackfix") {
            update_at.get_or_insert(i);
        } else if lower.starts_with("dlc") || lower == "dlcs" {
            has_dlc = true;
        } else if matches!(
            lower.as_str(),
            "incl" | "including" | "included" | "inc" | "with" | "+" | "&"
        ) || lower.starts_with("incl")
        {
            inclusion_at.get_or_insert(i);
        } else if lower == "repack" || lower == "repacked" {
            has_repack = true;
        } else if PASSWORD_WORDS.contains(&lower.as_str()) {
            // Not part of the title (`Game.Password-GROUP`).
        } else if token.bracketed {
            // Free text inside brackets (repacker name, comments): not part of the title.
            if REPACKERS.contains(&lower.as_str()) && group.is_none() {
                group = Some(token.text.clone());
            }
        } else if matches!(
            lower.as_str(),
            "x64"
                | "x86"
                | "64bit"
                | "32bit"
                | "win64"
                | "win32"
                | "proper"
                | "readnfo"
                | "internal"
                | "gog"
                | "steamrip"
        ) {
            // Technical tags.
        } else if lower == "complete"
            || lower == "goty"
            || lower == "deluxe"
            || lower == "ultimate"
            || lower == "definitive"
            || lower == "gold"
            || lower == "edition"
        {
            marker = false;
            if matches!(lower.as_str(), "complete" | "goty") && has_dlc {
                inclusion_at.get_or_insert(i);
            }
            if !title_done {
                title_words.push(token.text.clone());
            }
        } else {
            marker = false;
            if !title_done {
                title_words.push(token.text.clone());
            }
        }

        if marker && !token.bracketed {
            title_done = true;
        }
        i += 1;
    }

    if let Some(name) = &group
        && REPACKERS.contains(&name.to_lowercase().as_str())
    {
        has_repack = true;
    }

    // `Update.v1.10.incl.DLC` is an update, `Game.incl.Update.3` a complete game.
    let is_update =
        update_at.is_some_and(|update| inclusion_at.is_none_or(|inclusion| update < inclusion));
    parsed.lists_contents = inclusion_at.is_some();
    parsed.dlc_included = has_dlc && (inclusion_at.is_some() || has_repack);
    parsed.release_type = if is_update && !has_repack {
        ReleaseType::UpdateOnly
    } else if has_dlc && inclusion_at.is_none() && !has_repack {
        ReleaseType::DlcOnly
    } else if has_repack {
        ReleaseType::Repack
    } else {
        ReleaseType::Full
    };
    parsed.group = group;
    parsed.title = title_words.join(" ");
    parsed.password_protected = mentions_password(name);
    parsed
}

fn language_code(token: &Token) -> Option<String> {
    let lower = token.lower();
    // MULTi5, MULTI13…
    if let Some(count) = lower.strip_prefix("multi") {
        if count.is_empty() {
            return Some("MULTI".into());
        }
        if count.chars().all(|c| c.is_ascii_digit()) {
            return Some(format!("MULTI{count}"));
        }
        return None;
    }
    let normalized = lower.replace(['-', '_'], "");
    let (keyword, code) = LANGUAGES
        .iter()
        .find(|(keyword, _)| *keyword == normalized)?;
    if is_short_code(keyword)
        && !token.bracketed
        && token.text.chars().any(|c| c.is_ascii_lowercase())
    {
        return None;
    }
    Some((*code).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str) -> ParsedRelease {
        parse_release_name(name)
    }

    #[test]
    fn scene_release_with_version_and_group() {
        let p = parse("Cyberpunk.2077.v2.1.Phantom.Liberty-GOG");
        assert_eq!(p.title, "Cyberpunk 2077");
        assert_eq!(p.version.as_deref(), Some("2.1"));
        assert_eq!(p.group.as_deref(), Some("GOG"));
        assert_eq!(p.release_type, ReleaseType::Full);
    }

    #[test]
    fn plain_scene_release() {
        let p = parse("Hogwarts.Legacy-EMPRESS");
        assert_eq!(p.title, "Hogwarts Legacy");
        assert_eq!(p.version, None);
        assert_eq!(p.group.as_deref(), Some("EMPRESS"));
        assert_eq!(p.release_type, ReleaseType::Full);
        assert!(p.languages.is_empty());
    }

    #[test]
    fn repack_with_languages_and_dlcs() {
        let p = parse("Elden Ring v1.10.1 + 3 DLCs MULTi13 [FitGirl Repack]");
        assert_eq!(p.title, "Elden Ring");
        assert_eq!(p.version.as_deref(), Some("1.10.1"));
        assert_eq!(p.languages, ["MULTI13"]);
        assert_eq!(p.group.as_deref(), Some("FitGirl"));
        assert_eq!(p.release_type, ReleaseType::Repack);
        assert!(p.dlc_included);
    }

    #[test]
    fn dodi_repack_with_build() {
        let p = parse("Hades II Build 17890045 (DLC included) [DODI Repack]");
        assert_eq!(p.title, "Hades II");
        assert_eq!(p.build.as_deref(), Some("17890045"));
        assert_eq!(p.release_type, ReleaseType::Repack);
        assert!(p.dlc_included);
        assert_eq!(p.group.as_deref(), Some("DODI"));
    }

    #[test]
    fn update_only() {
        let p = parse("Baldurs.Gate.3.Update.v4.1.1.3735775-RUNE");
        assert_eq!(p.title, "Baldurs Gate 3");
        assert_eq!(p.version.as_deref(), Some("4.1.1.3735775"));
        assert_eq!(p.release_type, ReleaseType::UpdateOnly);
        assert_eq!(p.group.as_deref(), Some("RUNE"));
    }

    #[test]
    fn update_with_dotted_version() {
        let p = parse("Some.Game.Update.1.05-CODEX");
        assert_eq!(p.version.as_deref(), Some("1.05"));
        assert_eq!(p.release_type, ReleaseType::UpdateOnly);
    }

    #[test]
    fn update_from_a_version_to_another() {
        for name in [
            "Hades.II.Update.v1.2.to.v1.3-RUNE",
            "Hades II Update v1.2 - v1.3",
            "Hades.II.Update.1.2.to.1.3-RUNE",
            "Hades.II.Update.v1.3.from.v1.2-RUNE",
            "Hades II Update v1.2-v1.3",
        ] {
            let p = parse(name);
            assert_eq!(p.title, "Hades II", "{name}");
            assert_eq!(p.from_version.as_deref(), Some("1.2"), "{name}");
            assert_eq!(p.version.as_deref(), Some("1.3"), "{name}");
            assert_eq!(p.release_type, ReleaseType::UpdateOnly, "{name}");
        }
        assert_eq!(parse("Hades.II.v1.3-RUNE").from_version, None);
    }

    #[test]
    fn update_with_its_dlc_is_not_a_complete_game() {
        let p = parse("Elden.Ring.Update.v1.10.1.incl.DLC-RUNE");
        assert_eq!(p.release_type, ReleaseType::UpdateOnly);
        assert_eq!(p.version.as_deref(), Some("1.10.1"));
        assert!(p.dlc_included);
        // the other way round, the game is there
        let p = parse("Game.Name.Incl.Update.3-GRP");
        assert_eq!(p.release_type, ReleaseType::Full);
        let p = parse("Game Name + Update 3 [FitGirl Repack]");
        assert_eq!(p.release_type, ReleaseType::Repack);
    }

    #[test]
    fn numbered_and_dated_updates() {
        let p = parse("Game.Update.3-CODEX");
        assert_eq!(p.title, "Game");
        assert_eq!(p.update_number, Some(3));
        assert_eq!(p.version, None);
        assert_eq!(p.release_type, ReleaseType::UpdateOnly);
        let p = parse("Game.Update.20231205-CODEX");
        assert_eq!(p.version.as_deref(), Some("20231205"));
        assert_eq!(p.update_number, None);
        assert_eq!(parse("Frostpunk 2 v1.2.0-GRP").update_number, None);
    }

    #[test]
    fn crackfix_is_update_only() {
        assert_eq!(
            parse("Game.Name.Crackfix-RUNE").release_type,
            ReleaseType::UpdateOnly
        );
    }

    #[test]
    fn dlc_only() {
        let p = parse("Starfield.Shattered.Space.DLC-RUNE");
        assert_eq!(p.release_type, ReleaseType::DlcOnly);
        assert!(!p.dlc_included);
        assert_eq!(p.title, "Starfield Shattered Space");
    }

    #[test]
    fn dlc_included_in_full_release() {
        let p = parse("Game Name incl. All DLCs-ElAmigos");
        assert_eq!(p.release_type, ReleaseType::Repack);
        assert!(p.dlc_included);
        let p = parse("Game.Name.Incl.DLC-TENOKE");
        assert_eq!(p.release_type, ReleaseType::Full);
        assert!(p.dlc_included);
    }

    #[test]
    fn gog_offline_installer() {
        let p = parse("setup_the_witcher_3_wild_hunt_v4.04_(64bit)_(65012)");
        assert_eq!(p.version.as_deref(), Some("4.04"));
        assert_eq!(p.build.as_deref(), Some("65012"));
        assert!(p.title.contains("witcher"));
    }

    #[test]
    fn french_releases() {
        let p = parse("Game Name [FR] (2023)");
        assert_eq!(p.languages, ["FR"]);
        assert_eq!(p.title, "Game Name");
        let p = parse("Game.Name.MULTi5.TRUEFRENCH-GRP");
        assert_eq!(p.languages, ["MULTI5", "FR"]);
        let p = parse("Game Name VF + VOSTFR");
        assert_eq!(p.languages, ["FR"]);
    }

    #[test]
    fn language_codes_in_titles_are_ignored() {
        let p = parse("It Takes Two-CODEX");
        assert_eq!(p.title, "It Takes Two");
        assert!(p.languages.is_empty());
        let p = parse("De Blob 2 [EN]");
        assert_eq!(p.title, "De Blob 2");
        assert_eq!(p.languages, ["EN"]);
    }

    #[test]
    fn build_formats() {
        assert_eq!(
            parse("Game Build.12345-GRP").build.as_deref(),
            Some("12345")
        );
        assert_eq!(parse("Game Build12345-GRP").build.as_deref(), Some("12345"));
        assert_eq!(parse("Game_b9876_x64").build.as_deref(), Some("9876"));
    }

    #[test]
    fn numbers_in_titles_are_kept() {
        let p = parse("Half-Life 2 Episode One-GRP");
        assert_eq!(p.title, "Half-Life 2 Episode One");
        let p = parse("Frostpunk 2 v1.2.0-GRP");
        assert_eq!(p.title, "Frostpunk 2");
        assert_eq!(p.version.as_deref(), Some("1.2.0"));
    }

    #[test]
    fn version_keyword() {
        let p = parse("Game Name Version 1.5 [GOG]");
        assert_eq!(p.version.as_deref(), Some("1.5"));
        assert_eq!(p.title, "Game Name");
    }

    #[test]
    fn editions_stay_in_title() {
        let p = parse("The.Witcher.3.Wild.Hunt.Complete.Edition.v4.04-GOG");
        assert_eq!(p.title, "The Witcher 3 Wild Hunt Complete Edition");
        assert_eq!(p.version.as_deref(), Some("4.04"));
    }

    #[test]
    fn no_group_without_hyphen() {
        let p = parse("Game Name v1.0");
        assert_eq!(p.group, None);
        assert_eq!(p.version.as_deref(), Some("1.0"));
        let p = parse("Game Name - Deluxe");
        assert_eq!(p.group, None);
    }

    #[test]
    fn empty_and_garbage_input() {
        assert_eq!(parse(""), ParsedRelease::default());
        let p = parse("[[[((( -");
        assert_eq!(p.version, None);
    }

    #[test]
    fn bracketed_versions_and_tags() {
        let p = parse("Game Name (v1.2.3 + 2 DLCs) [Multi9] [Repack]");
        assert_eq!(p.title, "Game Name");
        assert_eq!(p.version.as_deref(), Some("1.2.3"));
        assert_eq!(p.languages, ["MULTI9"]);
        assert_eq!(p.release_type, ReleaseType::Repack);
        assert!(p.dlc_included);
    }

    #[test]
    fn date_versions_and_numeric_groups() {
        let p = parse("Game.Name.v20231205-TENOKE");
        assert_eq!(p.version.as_deref(), Some("20231205"));
        let p = parse("Game.Name.READNFO-RAZOR1911");
        assert_eq!(p.group.as_deref(), Some("RAZOR1911"));
        assert_eq!(p.title, "Game Name");
    }

    #[test]
    fn years_and_roman_numerals_stay_in_title() {
        let p = parse("Game Name (2023)");
        assert_eq!(p.title, "Game Name");
        assert_eq!(p.build, None);
        assert_eq!(
            parse("Microsoft Flight Simulator 2024-GRP").title,
            "Microsoft Flight Simulator 2024"
        );
        assert_eq!(
            parse("Grand.Theft.Auto.V.Enhanced-RUNE").title,
            "Grand Theft Auto V Enhanced"
        );
    }

    #[test]
    fn hyphenated_titles() {
        let p = parse("Spider-Man.Remastered-FLT");
        assert_eq!(p.title, "Spider-Man Remastered");
        assert_eq!(p.group.as_deref(), Some("FLT"));
        let p = parse("Spider-Man Remastered");
        assert_eq!(p.group, None);
        assert_eq!(p.title, "Spider-Man Remastered");
    }

    #[test]
    fn technical_tags_end_the_title() {
        let p = parse("Game Name x64 MULTi2-GRP");
        assert_eq!(p.title, "Game Name");
        assert_eq!(p.languages, ["MULTI2"]);
    }

    #[test]
    fn password_protected_releases() {
        for name in [
            "Hollow Knight v1.5.78 [Password]",
            "Game.Name.v1.2.PASSWORDED-GRP",
            "Jeu (mot de passe dans le fichier)",
            "Juego [Contraseña]",
            "Spiel.Passwort.Inside-GRP",
            "Game PW Protected",
        ] {
            assert!(parse_release_name(name).password_protected, "{name}");
        }
        let parsed = parse_release_name("Game.Name.Password-GRP");
        assert_eq!(parsed.title, "Game Name");
        for name in [
            "Hollow.Knight.v1.5.78-GOG",
            "Passage [FitGirl Repack]",
            "Pass the Pigs",
        ] {
            assert!(!parse_release_name(name).password_protected, "{name}");
        }
    }

    #[test]
    fn type_names_are_stable() {
        assert_eq!(ReleaseType::UpdateOnly.as_str(), "update_only");
        assert_eq!(ReleaseType::DlcOnly.as_str(), "dlc_only");
    }

    #[test]
    fn languages_of_the_five_interface_languages() {
        let parsed = parse_release_name("Hades.v1.38.MULTi5.FRENCH.SPANISH.ITALIAN.GERMAN-GRP");
        for code in ["MULTI5", "FR", "ES", "IT", "DE"] {
            assert!(
                parsed.languages.iter().any(|l| l == code),
                "{code} missing in {:?}",
                parsed.languages
            );
        }
        let parsed = parse_release_name("Hades [ESP] [ITALIANO] [DEU]");
        for code in ["ES", "IT", "DE"] {
            assert!(parsed.languages.iter().any(|l| l == code), "{code}");
        }
    }
}
