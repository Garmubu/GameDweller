//! Names of publishers and studios: what the user typed against the names of the stores.
//!
//! The stores write them their own way (`FromSoftware, Inc.`, `CAPCOM CO., LTD.`, `Ubisoft
//! Montreal`): case, accents, spaces, punctuation and legal forms do not count.

use std::collections::HashMap;

use gd_common::text::fold_accents;

/// Names searched for one request, the most frequent ones.
const MAX_COMPANIES: usize = 5;

/// Letters needed before a word still being typed is completed: "act" could be anything.
const MIN_PREFIX: usize = 4;

/// Legal forms, left out when they end a name.
const LEGAL_FORMS: &[&str] = &[
    "ab",
    "ag",
    "as",
    "bv",
    "co",
    "company",
    "corp",
    "corporation",
    "gmbh",
    "inc",
    "kk",
    "limited",
    "llc",
    "ltd",
    "nv",
    "oy",
    "plc",
    "pty",
    "sa",
    "sarl",
    "sas",
    "sl",
    "spa",
    "srl",
    "sro",
];

/// How a name answers what was typed, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    /// The name starts with the typed words: "Ubisoft" and "Ubisoft Montreal".
    Start,
    /// The typed letters are its initials: "EA" and "Electronic Arts".
    Initials,
    /// The words are elsewhere in the name: "Blizzard" and "Activision Blizzard".
    Inside,
    /// The last word is still being typed: "Activis" and "Activision".
    Prefix,
}

/// A name without what is between brackets: "Activision (Excluding Japan and Asia)".
fn without_brackets(name: &str) -> String {
    let mut kept = String::with_capacity(name.len());
    let mut depth = 0_usize;
    for c in name.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    kept
}

/// Words of a name, in lower case without accents, and without its legal form.
fn words(name: &str) -> Vec<String> {
    let name: String = fold_accents(&without_brackets(name))
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '.' | '\'' | '’'))
        .collect();
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    while words.len() > 1
        && words
            .last()
            .is_some_and(|word| LEGAL_FORMS.contains(&word.as_str()))
    {
        words.pop();
    }
    words
}

/// Whether consecutive words, starting at `start`, spell `typed`: "From Software" is written
/// "FromSoftware" as well.
fn spelled_from(words: &[String], start: usize, typed: &str) -> bool {
    let mut rest = typed;
    for word in &words[start..] {
        match rest.strip_prefix(word.as_str()) {
            Some("") => return true,
            Some(left) => rest = left,
            None => return false,
        }
    }
    false
}

fn compare(typed: &str, name: &str) -> Option<Match> {
    let typed = words(typed).concat();
    if typed.is_empty() {
        return None;
    }
    let words = words(name);
    if spelled_from(&words, 0, &typed) {
        return Some(Match::Start);
    }
    let initials: String = words
        .iter()
        .filter_map(|word| word.chars().next())
        .collect();
    if initials.chars().count() > 1 && initials == typed {
        return Some(Match::Initials);
    }
    if (1..words.len()).any(|start| spelled_from(&words, start, &typed)) {
        return Some(Match::Inside);
    }
    (typed.chars().count() >= MIN_PREFIX && words.concat().starts_with(&typed))
        .then_some(Match::Prefix)
}

/// Whether two names are the ones of the same company, legal form aside.
pub fn same_company(a: &str, b: &str) -> bool {
    words(a).concat() == words(b).concat()
}

/// The names that answer what was typed, the most frequent first. `found` tells how many
/// games carry each name.
pub fn matching(typed: &str, found: HashMap<String, usize>) -> Vec<String> {
    let mut names: Vec<(Match, usize, String)> = found
        .into_iter()
        .filter_map(|(name, games)| Some((compare(typed, &name)?, games, name)))
        .collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
    // Initials are shared by many names: only the first one is meant.
    let mut initials = names
        .iter()
        .filter(|(kind, games, _)| *kind == Match::Initials && *games > 1)
        .map(|(_, _, name)| name.clone());
    let meant = initials.next();
    drop(initials);
    let certain = |kind: Match, name: &String| {
        kind == Match::Start || (kind == Match::Initials && meant.as_ref() == Some(name))
    };
    // Weaker matches only count when nothing better was found.
    let level = [Match::Inside, Match::Prefix]
        .into_iter()
        .find(|level| names.iter().any(|(kind, ..)| kind == level))
        .filter(|_| !names.iter().any(|(kind, _, name)| certain(*kind, name)));
    names
        .into_iter()
        .filter(|(kind, _, name)| {
            level.map_or_else(|| certain(*kind, name), |level| *kind == level)
        })
        .map(|(_, _, name)| name)
        .take(MAX_COMPANIES)
        .collect()
}

/// Names shown to the user: each company once.
pub fn distinct(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        if !kept.iter().any(|other| same_company(other, &name)) {
            kept.push(name);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(typed: &str, names: &[(&str, usize)]) -> Vec<String> {
        matching(
            typed,
            names
                .iter()
                .map(|(name, games)| ((*name).to_owned(), *games))
                .collect(),
        )
    }

    #[test]
    fn spelling_and_legal_forms_do_not_count() {
        for (typed, name) in [
            ("From Software", "FromSoftware, Inc."),
            ("fromsoftware", "FromSoftware, Inc."),
            ("activision", "Activision"),
            ("capcom", "CAPCOM CO., LTD."),
            ("Capcom", "CAPCOM U.S.A., INC."),
            ("Ubisoft", "Ubisoft Montreal"),
            ("Square Enix Ltd", "SQUARE ENIX"),
            ("focus home", "Focus Home Interactive"),
            ("Blue Eclair", "Blue Éclair"),
        ] {
            assert_eq!(compare(typed, name), Some(Match::Start), "{typed} / {name}");
        }
        assert!(same_company("FromSoftware, Inc.", "FromSoftware"));
        assert!(!same_company("Ubisoft", "Ubisoft Montreal"));
        assert_eq!(compare("sega", "Segafredo Games"), Some(Match::Prefix));
        assert_eq!(compare("ea", "Eagle Dynamics"), None);
        assert_eq!(compare("...", "Activision"), None);
        // a name made of a legal form only keeps it
        assert_eq!(compare("Co", "Co."), Some(Match::Start));
    }

    #[test]
    fn studios_of_the_same_name_come_together() {
        assert_eq!(
            pick(
                "ubisoft",
                &[
                    ("Blue Byte", 4),
                    ("Ubisoft Montreal", 5),
                    ("Ubisoft", 20),
                    ("Gameloft", 1),
                ]
            ),
            ["Ubisoft", "Ubisoft Montreal"]
        );
    }

    #[test]
    fn initials_mean_the_most_frequent_name() {
        assert_eq!(
            pick(
                "EA",
                &[
                    ("Electronic Arts", 14),
                    ("EA Los Angeles", 2),
                    ("Endless Adventures", 2),
                    ("Epic Apes", 1),
                ]
            ),
            ["Electronic Arts", "EA Los Angeles"]
        );
        assert!(pick("GG", &[("Good Games", 1)]).is_empty());
    }

    #[test]
    fn weaker_matches_need_the_absence_of_better_ones() {
        let names = [("Blizzard Entertainment", 3), ("Activision Blizzard", 9)];
        assert_eq!(pick("blizzard", &names), ["Blizzard Entertainment"]);
        assert_eq!(pick("blizzard", &names[1..]), ["Activision Blizzard"]);
        assert_eq!(pick("activis", &[("Activision", 9)]), ["Activision"]);
        assert!(pick("act", &[("Activision", 9)]).is_empty());
    }

    #[test]
    fn a_company_is_shown_once() {
        let names = [
            "CAPCOM CO., LTD.",
            "Capcom",
            "Capcom USA",
            "Capcom Co., Ltd. (Japan)",
        ];
        assert_eq!(
            distinct(names.map(str::to_owned)),
            ["CAPCOM CO., LTD.", "Capcom USA"]
        );
    }
}
