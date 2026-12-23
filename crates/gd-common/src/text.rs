//! Text helpers: accented letters folded the same way everywhere (searches, relevance and
//! identifiers), compact names and hexadecimal.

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

/// Letters and digits of an ASCII name, lower case: `The_Witness-Win64` gives
/// `thewitnesswin64`.
pub fn compact(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Lower case hexadecimal of bytes (checksums, info hashes, registry data).
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Text of a log written in UTF-16 (little endian) or in UTF-8, as the Sandboxie service
/// does.
pub fn decode_log(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE])
        || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).take(64).all(|b| *b == 0));
    if utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .filter(|unit| *unit != 0xFEFF)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_in_both_encodings() {
        let utf16: Vec<u8> = "\u{feff}SBIE1307 x [B]"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_log(&utf16), "SBIE1307 x [B]");
        assert_eq!(decode_log(b"plain"), "plain");
    }

    #[test]
    fn compact_names_and_hexadecimal() {
        assert_eq!(compact("The_Witness-Win64 (é)"), "thewitnesswin64");
        assert_eq!(to_hex(&[0, 0x1F, 0xAB]), "001fab");
        assert_eq!(to_hex(&[]), "");
    }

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
