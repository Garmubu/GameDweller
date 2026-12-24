//! Releases of the DLC of a game. Their name often has no "DLC"
//! (`Elden.Ring.Shadow.of.the.Erdtree-RUNE`) and may as well be the one of the game sold with
//! its DLC: they are recognised with the names of the DLC, then told apart by their size.

use serde::{Deserialize, Serialize};

use crate::release_name::{ParsedRelease, ReleaseType};
use crate::relevance::{
    ADD_ON_WORDS, NEUTRAL_WORDS, TAG_WORDS, candidates, is_number, strip_article,
    strip_leading_tags, title_words,
};

/// A DLC of a game, as the store names it in English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dlc {
    pub appid: i64,
    pub title: String,
}

/// What a release named after a DLC holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DlcContent {
    /// The DLC alone.
    Only,
    /// The game and the DLC.
    WithGame,
    /// Neither the name nor the size tells.
    Unsure,
}

/// The DLC a release is named after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DlcMatch {
    pub appid: i64,
    pub title: String,
    pub content: DlcContent,
}

/// Words that say what the product is, around the name of a DLC.
const DLC_WORDS: &[&str] = &["dlc", "dlcs", "expansion", "addon"];
/// Words of an edition of the game that holds the DLC.
const EDITION_WORDS: &[&str] = &["edition", "complete", "goty", "ultimate", "deluxe", "gold"];
/// Shortest DLC name of one word looked for in the whole name of a release.
const SHORT_NAME: usize = 4;

fn is_dlc_word(word: &str) -> bool {
    DLC_WORDS.contains(&word)
}

/// Words that name a DLC, without those of the game: `shadow of erdtree`. `None` when they
/// name nothing in particular (`Season Pass`).
pub(crate) fn own_words(game_title: &str, dlc_title: &str) -> Option<Vec<String>> {
    let words = strip_article(title_words(dlc_title));
    let game = strip_article(title_words(game_title));
    let named_after = candidates(game_title, &game)
        .iter()
        .filter(|candidate| words.starts_with(&candidate.words))
        .map(|candidate| candidate.words.len())
        .max()
        .unwrap_or(0);
    let mut own: Vec<String> = words[named_after..]
        .iter()
        .skip_while(|word| is_dlc_word(word))
        .cloned()
        .collect();
    while own.last().is_some_and(|word| is_dlc_word(word)) {
        own.pop();
    }
    let says_something = own.iter().any(|word| {
        let known = [ADD_ON_WORDS, NEUTRAL_WORDS, TAG_WORDS];
        !is_number(word) && !known.iter().any(|list| list.contains(&word.as_str()))
    });
    says_something.then_some(own)
}

/// Whether two names are those of the same DLC of a game.
pub fn is_same_dlc(game_title: &str, one: &str, other: &str) -> bool {
    let own = own_words(game_title, one);
    own.is_some() && own == own_words(game_title, other)
}

/// Words that follow the name of the DLC in the title of a release named after it, `None`
/// when it is named after something else.
fn words_after(game_title: &str, own: &[String], release: &ParsedRelease) -> Option<Vec<String>> {
    let game = strip_article(title_words(game_title));
    let candidates = candidates(game_title, &game);
    // the name of the DLC alone is only trusted when the release says that it is one
    let alone = release.release_type == ReleaseType::DlcOnly && own.len() > 1;
    std::iter::once(release.title.as_str())
        .chain(release.title.split(['/', '|']))
        .flat_map(|title| {
            let words = strip_leading_tags(strip_article(title_words(title)));
            let starts = candidates
                .iter()
                .filter(|candidate| words.starts_with(&candidate.words))
                .map(|candidate| candidate.words.len())
                .chain(alone.then_some(0));
            starts
                .map(|start| words[start..].to_vec())
                .collect::<Vec<_>>()
        })
        .find_map(|rest| {
            let rest: Vec<String> = rest
                .into_iter()
                .skip_while(|word| is_dlc_word(word))
                .collect();
            let after = rest.strip_prefix(own)?;
            after
                .iter()
                .all(|word| {
                    let word = word.as_str();
                    [DLC_WORDS, NEUTRAL_WORDS, TAG_WORDS]
                        .iter()
                        .any(|list| list.contains(&word))
                })
                .then(|| after.to_vec())
        })
}

/// Whether the name of a release of the game mentions the DLC after its title
/// (`Cyberpunk.2077.v2.1.Phantom.Liberty-GOG`).
fn is_mentioned(own: &[String], release: &ParsedRelease, name: &str) -> bool {
    let is_group = |word: &String| {
        release
            .group
            .as_ref()
            .is_some_and(|group| group.to_lowercase() == *word)
    };
    let clear = match own {
        [word] => word.len() >= SHORT_NAME && !is_group(word),
        _ => true,
    };
    clear
        && title_words(name)
            .windows(own.len())
            .any(|words| words == own)
}

/// Whether a release named after a DLC also holds the game. `size` is the size of the
/// release, `game_size` the usual one of the complete game.
fn content(
    release: &ParsedRelease,
    has_game: bool,
    size: Option<i64>,
    game_size: Option<i64>,
) -> DlcContent {
    if release.release_type == ReleaseType::DlcOnly {
        return DlcContent::Only;
    }
    if has_game || release.dlc_included {
        return DlcContent::WithGame;
    }
    match (size, game_size) {
        (Some(size), Some(game)) if size.saturating_mul(2) < game => DlcContent::Only,
        (Some(size), Some(game)) if size.saturating_mul(4) >= game.saturating_mul(3) => {
            DlcContent::WithGame
        }
        _ => DlcContent::Unsure,
    }
}

/// The DLC a release is named after. `is_game` says that its title is the one of the game.
/// An update stays an update, whatever it adds.
pub fn find_dlc(
    game_title: &str,
    dlcs: &[Dlc],
    release: &ParsedRelease,
    name: &str,
    is_game: bool,
    size: Option<i64>,
    game_size: Option<i64>,
) -> Option<DlcMatch> {
    if release.release_type == ReleaseType::UpdateOnly {
        return None;
    }
    dlcs.iter()
        .filter_map(|dlc| {
            let own = own_words(game_title, &dlc.title)?;
            let has_game = match words_after(game_title, &own, release) {
                Some(after) => after
                    .iter()
                    .any(|word| EDITION_WORDS.contains(&word.as_str())),
                None if is_game && is_mentioned(&own, release, name) => release.lists_contents,
                None => return None,
            };
            Some((own.len(), dlc, has_game))
        })
        // the longest name, when one starts like another
        .max_by_key(|(length, _, _)| *length)
        .map(|(_, dlc, has_game)| DlcMatch {
            appid: dlc.appid,
            title: dlc.title.clone(),
            content: content(release, has_game, size, game_size),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_release_name;
    use crate::relevance::{LOW_RELEVANCE, release_relevance};

    const GB: i64 = 1 << 30;

    fn dlcs(titles: &[&str]) -> Vec<Dlc> {
        (1..)
            .zip(titles)
            .map(|(appid, title)| Dlc {
                appid,
                title: (*title).to_owned(),
            })
            .collect()
    }

    /// Finds the DLC of a release whose size is known, for a game of 50 GB.
    fn find(
        game: &str,
        titles: &[&str],
        name: &str,
        size: Option<i64>,
    ) -> Option<(i64, DlcContent)> {
        let parsed = parse_release_name(name);
        let score = release_relevance(game, None, &parsed.title, name);
        find_dlc(
            game,
            &dlcs(titles),
            &parsed,
            name,
            score >= LOW_RELEVANCE,
            size.map(|size| size * GB),
            Some(50 * GB),
        )
        .map(|found| (found.appid, found.content))
    }

    #[test]
    fn a_dlc_is_recognised_without_the_word_and_told_apart_by_its_size() {
        let find = |name: &str, size| {
            find(
                "ELDEN RING",
                &[
                    "ELDEN RING NIGHTREIGN Pack",
                    "ELDEN RING Shadow of the Erdtree",
                ],
                name,
                size,
            )
        };
        let name = "Elden.Ring.Shadow.of.the.Erdtree-RUNE";
        assert_eq!(find(name, Some(18)), Some((2, DlcContent::Only)));
        assert_eq!(find(name, Some(30)), Some((2, DlcContent::Unsure)));
        assert_eq!(find(name, Some(65)), Some((2, DlcContent::WithGame)));
        assert_eq!(find(name, None), Some((2, DlcContent::Unsure)));
        let edition = "Elden Ring: Shadow of the Erdtree Edition v1.12 [FitGirl Repack]";
        assert_eq!(find(edition, Some(20)), Some((2, DlcContent::WithGame)));
        for other in [
            "Elden.Ring.v1.10.1-RUNE",
            "Elden.Ring.Shadow.of.the.Erdtree.Update.v1.12.2-RUNE",
            "Elden.Ring.Shadow.of.the.Erdtree.Soundtrack-GRP",
            "Shadow.of.the.Erdtree-GRP",
        ] {
            assert_eq!(find(other, Some(18)), None, "{other}");
        }
    }

    #[test]
    fn the_game_may_be_named_without_its_subtitle() {
        let titles = [
            "The Witcher 3: Wild Hunt - Hearts of Stone",
            "The Witcher 3: Wild Hunt - Blood and Wine",
        ];
        for name in [
            "The.Witcher.3.Wild.Hunt.Blood.and.Wine-RELOADED",
            "The Witcher 3 - Blood and Wine",
            "The.Witcher.3.Wild.Hunt.DLC.Blood.and.Wine-GRP",
            "Blood.and.Wine.DLC-GRP",
        ] {
            assert_eq!(
                find("The Witcher 3: Wild Hunt", &titles, name, Some(15)),
                Some((2, DlcContent::Only)),
                "{name}"
            );
        }
    }

    #[test]
    fn a_dlc_may_be_named_after_the_version() {
        let find = |name: &str, size| {
            find(
                "Cyberpunk 2077",
                &["Cyberpunk 2077: Phantom Liberty"],
                name,
                Some(size),
            )
        };
        let gog = "Cyberpunk.2077.v2.1.Phantom.Liberty-GOG";
        assert_eq!(find(gog, 20), Some((1, DlcContent::Only)));
        assert_eq!(find(gog, 80), Some((1, DlcContent::WithGame)));
        // what a list of contents names comes with the game, even in a small repack
        let repack = "Cyberpunk 2077 v2.12 + Phantom Liberty [FitGirl Repack]";
        assert_eq!(find(repack, 20), Some((1, DlcContent::WithGame)));
        assert_eq!(find("Cyberpunk.2077.v2.1-GOG", 60), None);
    }

    #[test]
    fn names_that_say_nothing_are_not_looked_for() {
        assert_eq!(own_words("Hades", "Hades - Season Pass"), None);
        assert_eq!(own_words("Hades", "Hades"), None);
        assert_eq!(
            find("Hades", &["Hades: Rune"], "Hades.v1.2-RUNE", Some(9)),
            None
        );
        // the name of the group is not the one of a DLC
        assert_eq!(
            find("Hades", &["Hades: Kestrel"], "Hades.v1.2-KESTREL", Some(9)),
            None
        );
    }

    #[test]
    fn the_same_dlc_is_named_in_several_ways() {
        let game = "The Witcher 3: Wild Hunt";
        assert!(is_same_dlc(
            game,
            "The Witcher 3: Wild Hunt - Blood and Wine",
            "The Witcher 3 Blood and Wine Expansion",
        ));
        assert!(!is_same_dlc(
            game,
            "The Witcher 3: Wild Hunt - Blood and Wine",
            "The Witcher 3: Wild Hunt - Hearts of Stone",
        ));
        assert!(!is_same_dlc(game, "Season Pass", "Season Pass"));
    }
}
