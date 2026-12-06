//! Helpers shared by the connectors.

use std::time::Duration;

use url::Url;

use crate::error::{ClientError, ClientResult};

/// HTTP client of a connector: keeps the session cookies and does not follow redirections
/// (a redirection usually means a wrong address, such as the web page instead of the API).
pub fn client() -> ClientResult<reqwest::Client> {
    reqwest::Client::builder()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| ClientError::Network(e.to_string()))
}

/// Parses the web interface address (http or https only).
pub fn parse_base(url: &str) -> ClientResult<Url> {
    let url = Url::parse(url.trim())
        .map_err(|e| ClientError::Invalid(format!("invalid Web UI address: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ClientError::Invalid(
            "the Web UI address must use http or https".into(),
        ));
    }
    Ok(url)
}

/// Replaces the path of `base` (its query is dropped).
pub fn with_path(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.set_path(path);
    url
}

/// Path of `base` without its trailing slashes and without one of `suffixes`.
pub fn trimmed_path(base: &Url, suffixes: &[&str]) -> String {
    let mut path = base.path().trim_end_matches('/').to_owned();
    for suffix in suffixes {
        if let Some(stripped) = path.strip_suffix(suffix) {
            path = stripped.trim_end_matches('/').to_owned();
            break;
        }
    }
    path
}

/// Maps the HTTP status of an answer: redirection, authentication, missing address…
pub fn check(response: reqwest::Response) -> ClientResult<reqwest::Response> {
    let status = response.status().as_u16();
    match status {
        200..=299 => Ok(response),
        300..=399 => Err(ClientError::Redirect(
            response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned(),
        )),
        401 => Err(ClientError::Auth),
        403 => Err(ClientError::Forbidden),
        404 => Err(ClientError::NotFound(
            response
                .url()
                .as_str()
                .split('?')
                .next()
                .unwrap_or_default()
                .to_owned(),
        )),
        _ => Err(ClientError::Status(status)),
    }
}

/// Joins a folder and a name with the separator used by the client's system.
pub fn join_remote(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        return name.to_owned();
    }
    let separator = if dir.contains('\\') && !dir.contains('/') {
        '\\'
    } else {
        '/'
    };
    format!("{}{separator}{name}", dir.trim_end_matches(['/', '\\']))
}

/// Last element of a path, in either syntax.
pub fn base_name(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Standard base64 (with padding), used to send `.torrent` files in JSON.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn remote_paths() {
        assert_eq!(
            join_remote("D:\\Downloads\\", "Game"),
            "D:\\Downloads\\Game"
        );
        assert_eq!(join_remote("/data/torrents", "Game"), "/data/torrents/Game");
        assert_eq!(join_remote("", "Game"), "Game");
        assert_eq!(base_name("D:\\Downloads\\Game\\"), "Game");
        assert_eq!(base_name("/data/Game"), "Game");
    }

    #[test]
    fn paths_are_trimmed() {
        let url = parse_base("http://127.0.0.1:9091/transmission/rpc/").unwrap();
        assert_eq!(trimmed_path(&url, &["/rpc", "/web"]), "/transmission");
        let url = parse_base("http://127.0.0.1:9091").unwrap();
        assert_eq!(trimmed_path(&url, &["/rpc"]), "");
        assert!(parse_base("ftp://x").is_err());
        assert!(parse_base("localhost:8080").is_err());
    }
}
