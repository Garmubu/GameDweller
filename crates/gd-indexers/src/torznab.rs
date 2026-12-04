//! Torznab client (the protocol used by Jackett, Prowlarr and many trackers).

use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{IndexerError, IndexerResult};

/// Connection settings of a Torznab endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorznabConfig {
    /// Feed or API URL as entered by the user.
    pub url: String,
    pub api_key: Option<String>,
    pub categories: Vec<i64>,
}

/// An item of a Torznab search answer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorznabItem {
    pub title: String,
    pub guid: String,
    /// Download link of the `.torrent` file (may embed the API key).
    pub link: Option<String>,
    pub magnet: Option<String>,
    pub size: Option<i64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub info_hash: Option<String>,
    /// Publication date, Unix epoch milliseconds.
    pub published_at: Option<i64>,
    pub categories: Vec<i64>,
}

/// Capabilities of an endpoint (`t=caps`).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    pub server_title: Option<String>,
    pub search_available: bool,
    pub categories: Vec<(i64, String)>,
}

/// URL of the Torznab API: the URL itself when it already ends with `/api`, otherwise
/// `api` appended to it (Jackett feed URLs end with `/torznab/`).
pub fn api_url(base: &str) -> IndexerResult<Url> {
    let mut url =
        Url::parse(base.trim()).map_err(|e| IndexerError::Invalid(format!("invalid URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(IndexerError::Invalid(
            "the URL must use http or https".into(),
        ));
    }
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/').to_owned();
    if !path.ends_with("/api") {
        url.set_path(&format!("{path}/api"));
    }
    Ok(url)
}

fn request_url(config: &TorznabConfig, params: &[(&str, String)]) -> IndexerResult<Url> {
    let mut url = api_url(&config.url)?;
    {
        let mut query = url.query_pairs_mut();
        for (name, value) in params {
            query.append_pair(name, value);
        }
        if let Some(key) = config.api_key.as_deref().filter(|key| !key.is_empty()) {
            query.append_pair("apikey", key);
        }
    }
    Ok(url)
}

async fn get_text(http: &reqwest::Client, url: Url, timeout: Duration) -> IndexerResult<String> {
    let response = http.get(url).timeout(timeout).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(IndexerError::Status(status.as_u16()));
    }
    Ok(response.text().await?)
}

/// Queries the capabilities: used by the "Test" button.
pub async fn caps(
    http: &reqwest::Client,
    config: &TorznabConfig,
    timeout: Duration,
) -> IndexerResult<Caps> {
    let url = request_url(config, &[("t", "caps".into())])?;
    parse_caps(&get_text(http, url, timeout).await?)
}

/// Searches `query` in the configured categories.
pub async fn search(
    http: &reqwest::Client,
    config: &TorznabConfig,
    query: &str,
    timeout: Duration,
) -> IndexerResult<Vec<TorznabItem>> {
    let categories = config
        .categories
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut params = vec![
        ("t", "search".to_owned()),
        ("q", query.to_owned()),
        ("limit", "100".to_owned()),
        ("extended", "1".to_owned()),
    ];
    if !categories.is_empty() {
        params.push(("cat", categories));
    }
    let url = request_url(config, &params)?;
    parse_feed(&get_text(http, url, timeout).await?)
}

fn attribute(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attr| attr.key.as_ref() == name)
        .and_then(|attr| attr.unescape_value().ok().map(|value| value.into_owned()))
}

fn api_error(element: &BytesStart<'_>) -> IndexerError {
    let code = attribute(element, b"code").unwrap_or_default();
    let description = attribute(element, b"description").unwrap_or_else(|| "unknown error".into());
    if code.is_empty() {
        IndexerError::Api(description)
    } else {
        IndexerError::Api(format!("{description} (code {code})"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Title,
    Guid,
    Link,
    Size,
    PubDate,
    Category,
}

/// Parses a Torznab (RSS) search answer.
pub fn parse_feed(xml: &str) -> IndexerResult<Vec<TorznabItem>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut items = Vec::new();
    let mut current: Option<TorznabItem> = None;
    let mut field: Option<Field> = None;
    let mut seen_rss = false;
    let mut peers: Option<i64> = None;

    loop {
        match reader.read_event()? {
            Event::Start(element) => {
                let name = element.local_name();
                match name.as_ref() {
                    b"rss" | b"channel" => seen_rss = true,
                    b"item" => {
                        current = Some(TorznabItem::default());
                        peers = None;
                    }
                    b"error" => return Err(api_error(&element)),
                    other if current.is_some() => {
                        field = match other {
                            b"title" => Some(Field::Title),
                            b"guid" => Some(Field::Guid),
                            b"link" => Some(Field::Link),
                            b"size" => Some(Field::Size),
                            b"pubDate" => Some(Field::PubDate),
                            b"category" => Some(Field::Category),
                            _ => None,
                        };
                    }
                    _ => {}
                }
            }
            Event::Empty(element) => {
                let name = element.local_name();
                match name.as_ref() {
                    b"error" => return Err(api_error(&element)),
                    b"attr" => {
                        if let Some(item) = current.as_mut()
                            && let (Some(attr_name), Some(value)) =
                                (attribute(&element, b"name"), attribute(&element, b"value"))
                        {
                            apply_attribute(item, &attr_name, &value, &mut peers);
                        }
                    }
                    b"enclosure" => {
                        if let Some(item) = current.as_mut() {
                            if let Some(url) = attribute(&element, b"url") {
                                if url.starts_with("magnet:") {
                                    item.magnet.get_or_insert(url);
                                } else {
                                    item.link.get_or_insert(url);
                                }
                            }
                            if item.size.is_none() {
                                item.size = attribute(&element, b"length")
                                    .and_then(|length| length.parse().ok())
                                    .filter(|size| *size > 0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(text) => {
                if let (Some(item), Some(field)) = (current.as_mut(), field) {
                    let value = text
                        .unescape()
                        .map_err(|e| IndexerError::Parse(e.to_string()))?;
                    apply_field(item, field, value.trim());
                }
            }
            Event::CData(data) => {
                if let (Some(item), Some(field)) = (current.as_mut(), field) {
                    let value = data
                        .decode()
                        .map_err(|e| IndexerError::Parse(e.to_string()))?;
                    apply_field(item, field, value.trim());
                }
            }
            Event::End(element) => {
                if element.local_name().as_ref() == b"item" {
                    if let Some(mut item) = current.take() {
                        if item.leechers.is_none()
                            && let (Some(peers), Some(seeders)) = (peers, item.seeders)
                        {
                            item.leechers = Some((peers - seeders).max(0));
                        }
                        if item.guid.is_empty() {
                            item.guid = item
                                .info_hash
                                .clone()
                                .or_else(|| item.link.clone())
                                .or_else(|| item.magnet.clone())
                                .unwrap_or_else(|| item.title.clone());
                        }
                        if !item.title.is_empty() {
                            items.push(item);
                        }
                    }
                }
                field = None;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen_rss {
        return Err(IndexerError::Parse(
            "the answer is not a Torznab feed".into(),
        ));
    }
    Ok(items)
}

fn apply_field(item: &mut TorznabItem, field: Field, value: &str) {
    if value.is_empty() {
        return;
    }
    match field {
        Field::Title => item.title = value.to_owned(),
        Field::Guid => item.guid = value.to_owned(),
        Field::Link => {
            if value.starts_with("magnet:") {
                item.magnet.get_or_insert_with(|| value.to_owned());
            } else {
                item.link = Some(value.to_owned());
            }
        }
        Field::Size => item.size = value.parse().ok().filter(|size| *size > 0),
        Field::PubDate => item.published_at = parse_rfc2822(value),
        Field::Category => {
            if let Ok(category) = value.parse() {
                item.categories.push(category);
            }
        }
    }
}

fn apply_attribute(item: &mut TorznabItem, name: &str, value: &str, peers: &mut Option<i64>) {
    match name.to_ascii_lowercase().as_str() {
        "seeders" => item.seeders = value.parse().ok(),
        "peers" => *peers = value.parse().ok(),
        "leechers" => item.leechers = value.parse().ok(),
        "infohash" => {
            if value.len() == 40 && value.chars().all(|c| c.is_ascii_hexdigit()) {
                item.info_hash = Some(value.to_ascii_lowercase());
            }
        }
        "magneturl" => {
            if value.starts_with("magnet:") {
                item.magnet = Some(value.to_owned());
            }
        }
        "size" => {
            if item.size.is_none() {
                item.size = value.parse().ok().filter(|size| *size > 0);
            }
        }
        "category" => {
            if let Ok(category) = value.parse::<i64>()
                && !item.categories.contains(&category)
            {
                item.categories.push(category);
            }
        }
        _ => {}
    }
}

/// Parses a capabilities answer.
pub fn parse_caps(xml: &str) -> IndexerResult<Caps> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut caps = Caps::default();
    let mut seen_caps = false;
    loop {
        match reader.read_event()? {
            Event::Start(element) | Event::Empty(element) => match element.local_name().as_ref() {
                b"caps" => seen_caps = true,
                b"error" => return Err(api_error(&element)),
                b"server" => caps.server_title = attribute(&element, b"title"),
                b"search" => {
                    caps.search_available =
                        attribute(&element, b"available").as_deref() == Some("yes");
                }
                b"category" => {
                    if let (Some(id), Some(name)) =
                        (attribute(&element, b"id"), attribute(&element, b"name"))
                        && let Ok(id) = id.parse()
                    {
                        caps.categories.push((id, name));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen_caps {
        return Err(IndexerError::Parse(
            "the answer is not a Torznab capabilities document".into(),
        ));
    }
    Ok(caps)
}

/// Parses an RFC 2822 date (`Sat, 05 Dec 2026 10:00:00 +0000`) to epoch milliseconds.
pub fn parse_rfc2822(value: &str) -> Option<i64> {
    let value = value.trim();
    let value = match value.find(',') {
        Some(index) => value[index + 1..].trim(),
        None => value,
    };
    let mut parts = value.split_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month = match parts.next()?.to_ascii_lowercase().get(..3)? {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: i64 = time.next().map_or(Some(0), |s| s.parse().ok())?;
    let offset_minutes = match parts.next() {
        None => 0,
        Some(zone) => zone_offset(zone)?,
    };
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60;
    Some(seconds * 1_000)
}

fn zone_offset(zone: &str) -> Option<i64> {
    match zone.to_ascii_uppercase().as_str() {
        "GMT" | "UT" | "UTC" | "Z" => return Some(0),
        "EST" => return Some(-5 * 60),
        "EDT" => return Some(-4 * 60),
        "CST" => return Some(-6 * 60),
        "CDT" => return Some(-5 * 60),
        "MST" => return Some(-7 * 60),
        "MDT" => return Some(-6 * 60),
        "PST" => return Some(-8 * 60),
        "PDT" => return Some(-7 * 60),
        _ => {}
    }
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 60 + minutes))
}

/// Howard Hinnant's `days_from_civil` algorithm.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <title>Indexer</title>
    <item>
      <title>Game.Name.v1.2-GROUP</title>
      <guid>https://tracker.example/details/42</guid>
      <link>http://127.0.0.1:9117/dl/tracker/?jackett_apikey=KEY&amp;path=abc</link>
      <pubDate>Sat, 05 Dec 2026 10:00:00 +0000</pubDate>
      <size>1073741824</size>
      <category>4050</category>
      <enclosure url="http://127.0.0.1:9117/dl/tracker/?jackett_apikey=KEY&amp;path=abc" length="1073741824" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="12" />
      <torznab:attr name="peers" value="20" />
      <torznab:attr name="infohash" value="0123456789ABCDEF0123456789ABCDEF01234567" />
      <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567" />
    </item>
    <item>
      <title><![CDATA[Other & Game [FR]]]></title>
      <enclosure url="magnet:?xt=urn:btih:ffff" length="0" />
      <torznab:attr name="size" value="5000" />
      <torznab:attr name="seeders" value="0" />
    </item>
  </channel>
</rss>"#;

    #[test]
    fn parses_items() {
        let items = parse_feed(FEED).unwrap();
        assert_eq!(items.len(), 2);
        let first = &items[0];
        assert_eq!(first.title, "Game.Name.v1.2-GROUP");
        assert_eq!(first.guid, "https://tracker.example/details/42");
        assert_eq!(
            first.link.as_deref(),
            Some("http://127.0.0.1:9117/dl/tracker/?jackett_apikey=KEY&path=abc")
        );
        assert_eq!(first.size, Some(1_073_741_824));
        assert_eq!(first.seeders, Some(12));
        assert_eq!(first.leechers, Some(8));
        assert_eq!(
            first.info_hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert!(
            first
                .magnet
                .as_deref()
                .is_some_and(|m| m.starts_with("magnet:"))
        );
        assert_eq!(first.published_at, Some(1_796_464_800_000));
        assert_eq!(first.categories, [4050]);

        let second = &items[1];
        assert_eq!(second.title, "Other & Game [FR]");
        assert_eq!(second.magnet.as_deref(), Some("magnet:?xt=urn:btih:ffff"));
        assert_eq!(second.link, None);
        assert_eq!(second.size, Some(5000));
        assert_eq!(second.guid, "magnet:?xt=urn:btih:ffff");
    }

    #[test]
    fn reports_api_errors() {
        let xml = r#"<?xml version="1.0"?><error code="100" description="Invalid API Key" />"#;
        assert_eq!(
            parse_feed(xml),
            Err(IndexerError::Api("Invalid API Key (code 100)".into()))
        );
    }

    #[test]
    fn rejects_other_documents() {
        assert!(matches!(
            parse_feed("<html><body>Login</body></html>"),
            Err(IndexerError::Parse(_))
        ));
        assert!(parse_feed("not xml at all <<<").is_err());
    }

    #[test]
    fn empty_feed() {
        let xml = r#"<rss version="2.0"><channel><title>x</title></channel></rss>"#;
        assert!(parse_feed(xml).unwrap().is_empty());
    }

    #[test]
    fn parses_capabilities() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<caps>
  <server version="1.1" title="Jackett" />
  <searching>
    <search available="yes" supportedParams="q" />
  </searching>
  <categories>
    <category id="4000" name="PC">
      <subcat id="4050" name="PC/Games" />
    </category>
  </categories>
</caps>"#;
        let caps = parse_caps(xml).unwrap();
        assert_eq!(caps.server_title.as_deref(), Some("Jackett"));
        assert!(caps.search_available);
        assert_eq!(caps.categories, [(4000, "PC".to_owned())]);
        assert!(matches!(parse_caps("<rss/>"), Err(IndexerError::Parse(_))));
    }

    #[test]
    fn builds_api_urls() {
        assert_eq!(
            api_url("http://127.0.0.1:9117/api/v2.0/indexers/x/results/torznab/")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:9117/api/v2.0/indexers/x/results/torznab/api"
        );
        assert_eq!(
            api_url("http://localhost:9696/3/api").unwrap().as_str(),
            "http://localhost:9696/3/api"
        );
        assert_eq!(
            api_url("http://localhost:9696/3/api/?apikey=x")
                .unwrap()
                .as_str(),
            "http://localhost:9696/3/api"
        );
        assert!(api_url("ftp://x").is_err());
        assert!(api_url("nope").is_err());
    }

    #[test]
    fn request_urls_carry_parameters() {
        let config = TorznabConfig {
            url: "http://localhost:9696/3/api".into(),
            api_key: Some("k".into()),
            categories: vec![4050],
        };
        let url = request_url(
            &config,
            &[("t", "search".into()), ("q", "half life".into())],
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "http://localhost:9696/3/api?t=search&q=half+life&apikey=k"
        );
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_rfc2822("Thu, 01 Jan 1970 00:00:00 +0000"), Some(0));
        assert_eq!(
            parse_rfc2822("Sat, 05 Dec 2026 10:00:00 GMT"),
            Some(1_796_464_800_000)
        );
        assert_eq!(
            parse_rfc2822("5 Dec 2026 11:00:00 +0100"),
            Some(1_796_464_800_000)
        );
        assert_eq!(
            parse_rfc2822("Sat, 05 Dec 2026 05:00:00 EST"),
            Some(1_796_464_800_000)
        );
        assert_eq!(parse_rfc2822("garbage"), None);
        assert_eq!(parse_rfc2822("Sat, 05 Foo 2026 10:00:00 +0000"), None);
    }
}
