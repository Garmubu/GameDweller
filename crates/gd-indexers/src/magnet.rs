//! Magnet links: building one from an info hash, and reading the hash back.

use gd_common::text::to_hex;

use crate::cardigann::filters::query_escape;

const PREFIX: &str = "urn:btih:";

/// Magnet link of an info hash.
pub fn build_magnet(hash: &str, title: &str) -> String {
    let mut magnet = format!("magnet:?xt={PREFIX}{}", hash.trim());
    if !title.trim().is_empty() {
        magnet.push_str("&dn=");
        magnet.push_str(&query_escape(title.trim()));
    }
    magnet
}

/// Info hash of a magnet link as 40 lower case hexadecimal characters, read from its
/// hexadecimal or base32 form.
pub fn magnet_info_hash(magnet: &str) -> Option<String> {
    let start = magnet.to_ascii_lowercase().find(PREFIX)? + PREFIX.len();
    let hash: String = magnet[start..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    match hash.len() {
        40 if hash.chars().all(|c| c.is_ascii_hexdigit()) => Some(hash.to_ascii_lowercase()),
        32 => base32_to_hex(&hash),
        _ => None,
    }
}

/// Decodes a 32-character RFC 4648 base32 info hash to hexadecimal.
fn base32_to_hex(value: &str) -> Option<String> {
    let mut bits: u64 = 0;
    let mut bit_count = 0u32;
    let mut bytes = Vec::with_capacity(20);
    for c in value.chars() {
        let digit = match c.to_ascii_uppercase() {
            letter @ 'A'..='Z' => u64::from(letter as u8 - b'A'),
            number @ '2'..='7' => u64::from(number as u8 - b'2') + 26,
            _ => return None,
        };
        bits = (bits << 5) | digit;
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            bytes.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    (bytes.len() == 20).then(|| to_hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn hashes_are_read_in_both_forms() {
        assert_eq!(
            magnet_info_hash(&format!(
                "magnet:?xt=urn:btih:{}&dn=x",
                HASH.to_ascii_uppercase()
            )),
            Some(HASH.into())
        );
        assert_eq!(
            magnet_info_hash("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").as_deref(),
            Some(HASH)
        );
        assert_eq!(magnet_info_hash("magnet:?xt=urn:btih:SHORT"), None);
        assert_eq!(magnet_info_hash("https://example.org"), None);
    }

    #[test]
    fn built_links_are_read_back() {
        let magnet = build_magnet(HASH, "A Game: Deluxe");
        assert_eq!(
            magnet,
            format!("magnet:?xt=urn:btih:{HASH}&dn=A+Game%3A+Deluxe")
        );
        assert_eq!(magnet_info_hash(&magnet), Some(HASH.into()));
    }
}
