//! Trackers of a torrent, as shown to the user: the address of a tracker often holds the
//! passkey of the user, so only its site leaves the connectors.

use serde::Serialize;
use url::Url;

/// What a tracker answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerState {
    Working,
    /// Not contacted yet.
    Waiting,
    Error,
}

/// A tracker of a torrent, `None` for what the client does not tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tracker {
    /// Address without its path, its query and its account.
    pub site: String,
    pub state: Option<TrackerState>,
    /// Peers announced: those that have the whole torrent, and the others.
    pub seeds: Option<i64>,
    pub peers: Option<i64>,
    /// Last error, without links.
    pub message: Option<String>,
}

impl Tracker {
    /// A tracker the client tells nothing more of.
    pub fn new(address: &str) -> Self {
        Self {
            site: site(address),
            state: None,
            seeds: None,
            peers: None,
            message: None,
        }
    }

    pub fn failed(&mut self, message: &str) {
        self.state = Some(TrackerState::Error);
        self.message = Some(redact_links(message.trim())).filter(|text| !text.is_empty());
    }
}

/// `https://tracker.example/passkey/announce` → `https://tracker.example`
fn site(address: &str) -> String {
    let parsed = Url::parse(address).ok();
    let scheme = address.split("://").next().unwrap_or_default();
    match parsed.as_ref().and_then(|url| Some((url, url.host_str()?))) {
        Some((url, host)) => match url.port() {
            Some(port) => format!("{}://{host}:{port}", url.scheme()),
            None => format!("{}://{host}", url.scheme()),
        },
        None if scheme.len() < address.len() => format!("{scheme}://…"),
        None => "…".to_owned(),
    }
}

/// Reduces every link of a message to its site.
pub fn redact_links(text: &str) -> String {
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '(' | ')');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let start = rest[..at]
            .rfind(|c: char| !c.is_ascii_alphanumeric())
            .map_or(0, |i| {
                i + rest[i..].chars().next().map_or(1, char::len_utf8)
            });
        let end = rest[at..].find(ends).map_or(rest.len(), |i| at + i);
        out.push_str(&rest[..start]);
        out.push_str(&site(&rest[start..end]));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A count or an amount, `None` for the negative values the clients use for "unknown".
pub(crate) fn known(value: Option<i64>) -> Option<i64> {
    value.filter(|value| *value >= 0)
}

/// Same as [`known`] for a ratio, also refusing an infinite one.
pub(crate) fn known_ratio(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value >= 0.0)
}

#[cfg(test)]
mod tests;
