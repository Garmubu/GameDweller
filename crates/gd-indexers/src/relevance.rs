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
/// Mostly driven by how many words of the game title appear in the release title (recall),
/// a little by how many extra words the release has (precision), with a bonus when the
/// release starts with the game title. Releases often drop the subtitle
/// ("The Witcher 3: Wild Hunt" → "Witcher 3"), so the main title is also tried. A different
/// number (sequels, yearly editions) halves the score.
pub fn relevance(game_title: &str, release_title: &str) -> f64 {
    let release = title_words(release_title);
    let full = score(&title_words(game_title), &release);
    let main = main_title(game_title)
        .map(|main| score(&title_words(main), &release) * 0.95)
        .unwrap_or(0.0);
    full.max(main)
}

/// Part of a title before its subtitle (`Title: Subtitle`, `Title - Subtitle`).
fn main_title(title: &str) -> Option<&str> {
    let end = [":", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()?;
    let main = title[..end].trim();
    (!main.is_empty()).then_some(main)
}

fn is_number(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit())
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
    let prefix_bonus = if release.starts_with(game) { 0.1 } else { 0.0 };
    let mut value = (0.75 * recall + 0.25 * precision + prefix_bonus).min(1.0);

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
    }

    #[test]
    fn extra_words_lower_the_score_slightly() {
        let score = relevance("Cyberpunk 2077", "Cyberpunk 2077 Phantom Liberty");
        assert!(score > 0.9 && score < 1.0, "{score}");
    }

    #[test]
    fn unrelated_titles_score_low() {
        assert!(relevance("Elden Ring", "Dark Souls Remastered") < LOW_RELEVANCE);
        assert!(relevance("Portal 2", "Portal Knights") < LOW_RELEVANCE);
        assert!(relevance("Hades", "") == 0.0);
    }

    #[test]
    fn partial_matches_are_in_between() {
        let score = relevance("The Witcher 3: Wild Hunt", "Witcher 3 GOTY");
        assert!(score > LOW_RELEVANCE, "{score}");
        let sequel = relevance("Hades II", "Hades");
        assert!(sequel < LOW_RELEVANCE, "{sequel}");
        let other_year = relevance(
            "Microsoft Flight Simulator 2020",
            "Microsoft Flight Simulator 2024",
        );
        assert!(other_year < LOW_RELEVANCE, "{other_year}");
        let year_tag = relevance("Game Name", "Game Name 2023");
        assert!(year_tag > 0.9, "{year_tag}");
    }

    #[test]
    fn main_title_is_extracted() {
        assert_eq!(
            main_title("The Witcher 3: Wild Hunt"),
            Some("The Witcher 3")
        );
        assert_eq!(
            main_title("Star Wars - Knights of the Old Republic"),
            Some("Star Wars")
        );
        assert_eq!(main_title("Portal 2"), None);
    }
}
