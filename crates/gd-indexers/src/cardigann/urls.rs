//! Minimal URL handling for the indexer engine: RFC 3986 reference resolution and the parts
//! the definitions read (`.DownloadUri.*`).

/// Parts of an absolute URL.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parts {
    pub scheme: String,
    /// `host[:port]`, without user information.
    pub authority: String,
    pub host: String,
    pub port: String,
    pub path: String,
    /// Query without `?`, `None` when absent.
    pub query: Option<String>,
}

impl Parts {
    pub fn path_and_query(&self) -> String {
        let path = if self.path.is_empty() {
            "/"
        } else {
            &self.path
        };
        match &self.query {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        }
    }

    /// Value of a query parameter (first occurrence, `+` and percent-escapes decoded).
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        let Some(query) = &self.query else {
            return Vec::new();
        };
        query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                (
                    super::filters::query_unescape(k).unwrap_or_else(|| k.to_owned()),
                    super::filters::query_unescape(v).unwrap_or_else(|| v.to_owned()),
                )
            })
            .collect()
    }
}

/// Splits an absolute URL (`scheme://authority/path?query#fragment`).
pub fn parse(url: &str) -> Option<Parts> {
    let url = url.trim();
    let colon = url.find(':')?;
    let scheme = &url[..colon];
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let rest = &url[colon + 1..];
    let rest = rest.split('#').next().unwrap_or_default();
    let (authority, rest) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find(['/', '?']).unwrap_or(after.len());
            (&after[..end], &after[end..])
        }
        None => ("", rest),
    };
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q.to_owned())),
        None => (rest, None),
    };
    let (host, port) = if authority.starts_with('[') {
        match authority.find(']') {
            Some(end) => (
                authority[..=end].to_owned(),
                authority[end + 1..].trim_start_matches(':').to_owned(),
            ),
            None => (authority.to_owned(), String::new()),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => (h.to_owned(), p.to_owned()),
            _ => (authority.to_owned(), String::new()),
        }
    };
    Some(Parts {
        scheme: scheme.to_ascii_lowercase(),
        authority: authority.to_owned(),
        host: host.to_ascii_lowercase(),
        port,
        path: path.to_owned(),
        query,
    })
}

fn remove_dot_segments(path: &str) -> String {
    let mut output: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    for (index, segment) in segments.iter().enumerate() {
        let last = index == segments.len() - 1;
        match *segment {
            "." => {
                if last {
                    output.push("");
                }
            }
            ".." => {
                if output.len() > 1 {
                    output.pop();
                }
                if last {
                    output.push("");
                }
            }
            s => output.push(s),
        }
    }
    let joined = output.join("/");
    if path.starts_with('/') && !joined.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

/// Resolves `reference` against the absolute URL `base` (RFC 3986 section 5.2).
pub fn resolve(base: &str, reference: &str) -> Option<String> {
    let reference = reference.trim();
    if parse(reference).is_some_and(|p| !p.scheme.is_empty()) && reference.contains(':') {
        let scheme_end = reference.find(':')?;
        // "host:port/path" is not an absolute URL: only accept known schemes
        let scheme = reference[..scheme_end].to_ascii_lowercase();
        if matches!(scheme.as_str(), "http" | "https" | "magnet" | "ftp" | "udp") {
            return Some(reference.to_owned());
        }
    }
    let base = parse(base)?;
    let fragmentless = reference.split('#').next().unwrap_or_default();
    if let Some(after) = fragmentless.strip_prefix("//") {
        return Some(format!("{}://{after}", base.scheme));
    }
    let (ref_path, ref_query) = match fragmentless.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (fragmentless, None),
    };
    let (path, query) = if ref_path.is_empty() {
        (
            base.path.clone(),
            ref_query.map(str::to_owned).or(base.query.clone()),
        )
    } else if ref_path.starts_with('/') {
        (remove_dot_segments(ref_path), ref_query.map(str::to_owned))
    } else {
        let directory = match base.path.rfind('/') {
            Some(end) => &base.path[..=end],
            None => "/",
        };
        let merged = if base.path.is_empty() {
            format!("/{ref_path}")
        } else {
            format!("{directory}{ref_path}")
        };
        (remove_dot_segments(&merged), ref_query.map(str::to_owned))
    };
    let path = if path.is_empty() {
        "/".to_owned()
    } else {
        path
    };
    Some(match query {
        Some(q) => format!("{}://{}{}?{}", base.scheme, base.authority, path, q),
        None => format!("{}://{}{}", base.scheme, base.authority, path),
    })
}

/// Host of a URL, lower-case.
pub fn host(url: &str) -> Option<String> {
    parse(url).map(|p| p.host).filter(|h| !h.is_empty())
}

/// Whether two hosts belong to the same site: equal, one a subdomain of the other, or the
/// same last two labels (`api.example.org` and `www.example.org`).
pub fn same_site(a: &str, b: &str) -> bool {
    let a = a.trim_start_matches("www.");
    let b = b.trim_start_matches("www.");
    if a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}")) {
        return true;
    }
    let tail = |h: &str| {
        let labels: Vec<&str> = h.rsplit('.').take(2).collect();
        (labels.len() == 2).then(|| format!("{}.{}", labels[1], labels[0]))
    };
    matches!((tail(a), tail(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution() {
        let base = "https://site.example/browse/list.php?page=2";
        assert_eq!(
            resolve(base, "details.php?id=1").unwrap(),
            "https://site.example/browse/details.php?id=1"
        );
        assert_eq!(resolve(base, "/t/1").unwrap(), "https://site.example/t/1");
        assert_eq!(
            resolve(base, "../dl/1.torrent").unwrap(),
            "https://site.example/dl/1.torrent"
        );
        assert_eq!(
            resolve(base, "?page=3").unwrap(),
            "https://site.example/browse/list.php?page=3"
        );
        assert_eq!(
            resolve(base, "//cdn.example/x").unwrap(),
            "https://cdn.example/x"
        );
        assert_eq!(
            resolve(base, "http://other.example/a").unwrap(),
            "http://other.example/a"
        );
        assert_eq!(
            resolve(base, "magnet:?xt=urn:btih:abc").unwrap(),
            "magnet:?xt=urn:btih:abc"
        );
        assert_eq!(
            resolve("https://site.example/", " search/a b/ ").unwrap(),
            "https://site.example/search/a b/"
        );
        assert_eq!(
            resolve("https://site.example", "x").unwrap(),
            "https://site.example/x"
        );
        assert_eq!(
            resolve(base, "").unwrap(),
            "https://site.example/browse/list.php?page=2"
        );
    }

    #[test]
    fn parts_and_sites() {
        let parts = parse("https://user@Site.example:8443/dl.php?id=5&n=a+b#top").unwrap();
        assert_eq!(parts.host, "site.example");
        assert_eq!(parts.port, "8443");
        assert_eq!(parts.path_and_query(), "/dl.php?id=5&n=a+b");
        assert_eq!(parts.query_pairs()[1], ("n".into(), "a b".into()));
        assert!(same_site("www.site.example", "site.example"));
        assert!(same_site("api.site.example", "site.example"));
        assert!(!same_site("site.example", "evil.example"));
        assert!(parse("no scheme").is_none());
    }
}
