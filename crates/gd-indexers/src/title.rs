//! Repair of the release titles some sites send damaged.

use crate::cardigann::dom::unescape;

/// Passes made to undo a text damaged more than once.
const PASSES: usize = 3;

/// Repairs a release title: HTML entities left in the text (`Pok&eacute;mon`, even encoded
/// twice), UTF-8 read as Latin-1 or Windows-1252 (`PokÃ©mon`), quotes escaped with a
/// backslash and non-breaking spaces. A title without these marks is returned unchanged.
pub fn clean_title(title: &str) -> String {
    let mut text = title.to_owned();
    for _ in 0..PASSES {
        if !has_entity(&text) {
            break;
        }
        text = unescape(&text);
    }
    for _ in 0..PASSES {
        match repair_mojibake(&text) {
            Some(repaired) => text = repaired,
            None => break,
        }
    }
    if text.contains(['\\', '\u{a0}']) {
        text = text
            .replace("\\'", "'")
            .replace("\\\"", "\"")
            .replace('\u{a0}', " ");
    }
    text
}

/// Whether the text holds a complete character reference (`&eacute;`, `&#233;`).
fn has_entity(text: &str) -> bool {
    text.split('&').skip(1).any(|after| {
        after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .is_some_and(|end| end > 1 && after[end..].starts_with(';'))
    })
}

/// Undoes one reading of UTF-8 as Latin-1 or Windows-1252: when every character is one byte
/// of those encodings and the bytes are valid UTF-8, they are what the site meant. Real text
/// almost never passes: an accented letter alone is not followed by the continuation bytes
/// UTF-8 needs.
fn repair_mojibake(text: &str) -> Option<String> {
    // Lead bytes of the Latin and Cyrillic letters and of the punctuation in UTF-8.
    if !text.contains(['Â', 'Ã', 'Ä', 'Å', 'Æ', 'Ð', 'Ñ', 'â']) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len());
    let mut buffer = [0u8; 4];
    for c in text.chars() {
        if let Ok(byte) = u8::try_from(u32::from(c)) {
            bytes.push(byte);
            continue;
        }
        let (encoded, _, unmappable) = encoding_rs::WINDOWS_1252.encode(c.encode_utf8(&mut buffer));
        if unmappable || encoded.len() != 1 {
            return None;
        }
        bytes.extend_from_slice(&encoded);
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|repaired| repaired != text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_titles_are_repaired() {
        for (received, expected) in [
            (
                "Am&eacute;lie (2001) BDRip 1080p",
                "Amélie (2001) BDRip 1080p",
            ),
            (
                "Amelie [AmÃ©lie Poulain].2001",
                "Amelie [Amélie Poulain].2001",
            ),
            ("d_AmÃ©lie.Poulain.MP4", "d_Amélie.Poulain.MP4"),
            (r"Baldur\'s Gate", "Baldur's Gate"),
            ("Pok&amp;eacute;mon", "Pokémon"),
            ("Pok&#233;mon &#xE9;", "Pokémon é"),
            ("Pok&eacute;mon&nbsp;(2001)", "Pokémon (2001)"),
            ("Lâ€™Ã©cole 2001", "L’école 2001"),
            ("PokÃƒÂ©mon", "Pokémon"),
            ("Ð¡Ñ‚Ð°Ð»ÐºÐµÑ€ 1979 1080p", "Сталкер 1979 1080p"),
        ] {
            assert_eq!(clean_title(received), expected, "{received}");
        }
    }

    #[test]
    fn sound_titles_are_unchanged() {
        for title in [
            "Fast & Furious 2009 1080p",
            "Tom&Jerry 2021",
            "AT&ltd Edition",
            "Pokémon (2001) MULTi",
            "SÃO PAULO 2010",
            "PÂTÉ 2020",
            "ESPAÑA 2019",
            "Cœur de pirate 2010",
            "Ålesund Ärzte 2015",
            "Portal.2-GROUP",
            "千と千尋の神隠し 2001",
            "Sex & The City (2008) [1080p] MULTi",
        ] {
            assert_eq!(clean_title(title), title);
        }
    }
}
