//! API keys inside download links.
//!
//! Torznab download links usually embed the API key (`apikey=…`, `jackett_apikey=…`).
//! Links are stored with a placeholder instead of the key, which is restored from the
//! Windows Credential Manager when the link is used.

use url::Url;

/// Replaces the API key in stored links.
pub const API_KEY_PLACEHOLDER: &str = "GD_API_KEY";

const KEY_PARAMETERS: [&str; 4] = ["apikey", "api_key", "jackett_apikey", "x-api-key"];

fn is_key_parameter(name: &str) -> bool {
    KEY_PARAMETERS.contains(&name.to_ascii_lowercase().as_str())
}

/// Returns the link with every API key parameter value replaced by the placeholder.
/// Links that cannot be parsed are returned unchanged.
pub fn redact_api_key(link: &str) -> String {
    let Ok(mut url) = Url::parse(link) else {
        return link.to_owned();
    };
    if !url.query_pairs().any(|(name, _)| is_key_parameter(&name)) {
        return link.to_owned();
    }
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| {
            let value = if is_key_parameter(&name) {
                API_KEY_PLACEHOLDER.to_owned()
            } else {
                value.into_owned()
            };
            (name.into_owned(), value)
        })
        .collect();
    url.query_pairs_mut().clear().extend_pairs(pairs);
    url.into()
}

/// Puts the API key back into a link stored by [`redact_api_key`].
pub fn restore_api_key(link: &str, api_key: Option<&str>) -> String {
    let Ok(mut url) = Url::parse(link) else {
        return link.to_owned();
    };
    if !url
        .query_pairs()
        .any(|(_, value)| value == API_KEY_PLACEHOLDER)
    {
        return link.to_owned();
    }
    let key = api_key.unwrap_or_default();
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| {
            let value = if value == API_KEY_PLACEHOLDER {
                key.to_owned()
            } else {
                value.into_owned()
            };
            (name.into_owned(), value)
        })
        .collect();
    url.query_pairs_mut().clear().extend_pairs(pairs);
    url.into()
}

/// Removes the API key from a text (error messages, logs).
pub fn mask_secret(text: &str, secret: Option<&str>) -> String {
    match secret.filter(|secret| secret.len() >= 4) {
        Some(secret) => text.replace(secret, "***"),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_and_restores_jackett_links() {
        let link = "http://127.0.0.1:9117/dl/x/?jackett_apikey=SECRET123&path=abc%3D&file=Game";
        let stored = redact_api_key(link);
        assert!(!stored.contains("SECRET123"));
        assert!(stored.contains("jackett_apikey=GD_API_KEY"));
        let restored = restore_api_key(&stored, Some("SECRET123"));
        assert!(restored.contains("jackett_apikey=SECRET123"));
        assert!(restored.contains("file=Game"));
    }

    #[test]
    fn redacts_prowlarr_links() {
        let link = "http://localhost:9696/2/download?apikey=abcdef&link=xyz&file=Some+Game";
        let stored = redact_api_key(link);
        assert_eq!(
            stored,
            "http://localhost:9696/2/download?apikey=GD_API_KEY&link=xyz&file=Some+Game"
        );
    }

    #[test]
    fn links_without_key_are_unchanged() {
        let link = "https://example.org/torrent/123.torrent";
        assert_eq!(redact_api_key(link), link);
        assert_eq!(restore_api_key(link, Some("k")), link);
        assert_eq!(redact_api_key("not a url"), "not a url");
    }

    #[test]
    fn masks_secrets_in_messages() {
        assert_eq!(
            mask_secret("error for key abcdef", Some("abcdef")),
            "error for key ***"
        );
        assert_eq!(mask_secret("error", Some("ab")), "error");
        assert_eq!(mask_secret("error", None), "error");
    }
}
