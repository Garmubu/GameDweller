//! Accented letters, folded the same way everywhere: searches, relevance and identifiers.

/// Base letter of an accented letter (`é` gives `e`); any other character is returned as is.
/// Ligatures, which stand for two letters, are left alone: see [`fold_letter`].
pub fn strip_diacritic(c: char) -> char {
    const MAP: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("ÀÁÂÃÄÅĀĂĄ", 'A'),
        ("çćĉċč", 'c'),
        ("ÇĆĈĊČ", 'C'),
        ("ďđ", 'd'),
        ("ĎĐ", 'D'),
        ("èéêëēĕėęě", 'e'),
        ("ÈÉÊËĒĔĖĘĚ", 'E'),
        ("ĝğġģ", 'g'),
        ("ĜĞĠĢ", 'G'),
        ("ìíîïĩīĭįı", 'i'),
        ("ÌÍÎÏĨĪĬĮİ", 'I'),
        ("ñńņňŉ", 'n'),
        ("ÑŃŅŇ", 'N'),
        ("òóôõöøōŏő", 'o'),
        ("ÒÓÔÕÖØŌŎŐ", 'O'),
        ("ŕŗř", 'r'),
        ("ŔŖŘ", 'R'),
        ("śŝşš", 's'),
        ("ŚŜŞŠ", 'S'),
        ("ţťŧ", 't'),
        ("ŢŤŦ", 'T'),
        ("ùúûüũūŭůűų", 'u'),
        ("ÙÚÛÜŨŪŬŮŰŲ", 'U'),
        ("ýÿŷ", 'y'),
        ("ÝŸŶ", 'Y'),
        ("źżž", 'z'),
        ("ŹŻŽ", 'Z'),
    ];
    if c.is_ascii() {
        return c;
    }
    MAP.iter()
        .find(|(accented, _)| accented.contains(c))
        .map_or(c, |(_, base)| *base)
}

/// Plain letters standing for a character: accents removed, `œ` gives `oe`, `ß` gives `ss`,
/// a combining accent (decomposed text) gives nothing.
pub fn fold_letter(c: char) -> impl Iterator<Item = char> {
    let several = match c {
        'œ' => Some("oe"),
        'Œ' => Some("OE"),
        'æ' => Some("ae"),
        'Æ' => Some("AE"),
        'ß' => Some("ss"),
        'ẞ' => Some("SS"),
        'ł' => Some("l"),
        'Ł' => Some("L"),
        'ș' => Some("s"),
        'Ș' => Some("S"),
        'ț' => Some("t"),
        'Ț' => Some("T"),
        '\u{0300}'..='\u{036F}' => Some(""),
        _ => None,
    };
    let single = several.is_none().then(|| strip_diacritic(c));
    several.unwrap_or_default().chars().chain(single)
}

/// The text with every letter folded by [`fold_letter`].
pub fn fold_accents(text: &str) -> String {
    text.chars().flat_map(fold_letter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_and_ligatures_are_folded() {
        assert_eq!(fold_accents("Pokémon Écarlate"), "Pokemon Ecarlate");
        assert_eq!(fold_accents("Œuvre Æon Straße"), "OEuvre AEon Strasse");
        assert_eq!(fold_accents("Łódź Žďár Țară Győr"), "Lodz Zdar Tara Gyor");
        // decomposed form: the letter then its combining accent
        assert_eq!(fold_accents("Pokemo\u{0301}n"), "Pokemon");
        assert_eq!(fold_accents("Сталкер 千と"), "Сталкер 千と");
        assert_eq!(strip_diacritic('œ'), 'œ');
    }
}
