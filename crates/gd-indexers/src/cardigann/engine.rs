//! Cardigann engine: runs a definition with the user's settings (login, search, download).
//! Ported from Prowlarr's `CardigannRequestGenerator`, `CardigannParser` and
//! `CardigannBase` through cinearr.
//!
//! The network goes through a [`Transport`], so the engine is tested without a network.
//! Requests stay on the site chosen by the user: a redirection to another domain is refused,
//! except for the `.torrent` file itself.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::categories;
use super::dates;
use super::definition::{
    Definition, ErrorBlock, Headers, SearchPath, SelectorBlock, SelectorField,
};
use super::dom::{DOCUMENT, Dom, NodeId};
use super::filters::{
    apply_filters, coerce_double, coerce_int, get_bytes, long_from_string, query_escape,
    query_escape_bytes, query_unescape,
};
use super::json;
use super::selector::{self, Selector};
use super::template::{Var, Vars, apply_template};
use super::urls;

/// Browser user agent sent to the sites, as Prowlarr does.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

const MAX_REDIRECTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Form fields of a POST request.
    pub form: Option<Vec<(String, String)>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn is_redirect(&self) -> bool {
        (300..400).contains(&self.status) && self.header("location").is_some()
    }
}

/// Network failure of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// The address could not be resolved (DNS blocking or obsolete mirror).
    Dns(String),
    Timeout,
    Network(String),
}

/// HTTP access of an indexer. Redirections are never followed by the transport; cookies set
/// by the site are kept between requests of the same indexer.
pub trait Transport: Send + Sync {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = std::result::Result<HttpResponse, TransportError>> + Send;

    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> + Send;

    /// Decodes a page written in the site's character set.
    fn decode(&self, bytes: &[u8], _encoding: &str) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Encodes text in the site's character set (query strings).
    fn encode(&self, text: &str, _encoding: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }
}

/// Failure of an indexer operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// The site's address could not be resolved.
    Dns(String),
    Timeout,
    Network(String),
    Status(u16),
    /// The site sent the search back to its login page.
    SessionExpired,
    /// The login did not succeed (credentials or cookie).
    LoginFailed,
    /// HTTP 401 at login.
    Credentials,
    /// The cookie login method needs a cookie.
    CookieRequired,
    Captcha,
    /// Protection page of Cloudflare (or similar): not bypassed.
    Cloudflare,
    UnsupportedLogin(String),
    LoginForm(String),
    /// Message shown by the site.
    Site(String),
    /// Redirection outside the site, or unexpected.
    Redirect(String),
    /// Unusable answer, definition or template.
    Parse(String),
    NotTorrent,
    NoDownloadLink,
}

impl EngineError {
    /// Variable part of the message (host, status, message of the site...).
    pub fn detail(&self) -> Option<String> {
        match self {
            EngineError::Dns(text)
            | EngineError::Network(text)
            | EngineError::UnsupportedLogin(text)
            | EngineError::LoginForm(text)
            | EngineError::Site(text)
            | EngineError::Redirect(text)
            | EngineError::Parse(text) => Some(text.clone()),
            EngineError::Status(status) => Some(status.to_string()),
            _ => None,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            EngineError::Dns(_) => "indexer.dns",
            EngineError::Timeout => "indexer.timeout",
            EngineError::Network(_) => "indexer.network",
            EngineError::Status(401 | 403) => "indexer.unauthorized",
            EngineError::Status(_) => "indexer.status",
            EngineError::SessionExpired => "indexer.session_expired",
            EngineError::LoginFailed => "indexer.login_failed",
            EngineError::Credentials => "indexer.credentials",
            EngineError::CookieRequired => "indexer.cookie_required",
            EngineError::Captcha => "indexer.captcha",
            EngineError::Cloudflare => "indexer.cloudflare",
            EngineError::UnsupportedLogin(_) => "indexer.login_method",
            EngineError::LoginForm(_) => "indexer.login_form",
            EngineError::Site(_) => "indexer.site_error",
            EngineError::Redirect(_) => "indexer.redirect",
            EngineError::Parse(_) => "indexer.parse",
            EngineError::NotTorrent => "indexer.not_torrent",
            EngineError::NoDownloadLink => "indexer.no_download_link",
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Dns(host) => write!(
                f,
                "address {host} not found: the site may be blocked by the internet provider (DNS blocking) or the mirror no longer exists; choose another address of the indexer"
            ),
            EngineError::Timeout => f.write_str("no answer within the time limit"),
            EngineError::Network(message) => write!(f, "network error: {message}"),
            EngineError::Status(status) => write!(f, "the site answered with HTTP status {status}"),
            EngineError::SessionExpired => f.write_str(
                "redirected to the login page (session expired or invalid credentials)",
            ),
            EngineError::LoginFailed => {
                f.write_str("login failed: check the credentials or the cookie")
            }
            EngineError::Credentials => f.write_str("credentials refused (HTTP 401)"),
            EngineError::CookieRequired => {
                f.write_str("enter the session cookie in the settings of the indexer")
            }
            EngineError::Captcha => f.write_str(
                "this site asks for a captcha at login: use the cookie method if the definition offers it",
            ),
            EngineError::Cloudflare => f.write_str(
                "the site shows an anti-robot protection page (Cloudflare): GameDweller does not bypass it",
            ),
            EngineError::UnsupportedLogin(method) => {
                write!(f, "login method {method:?} not supported")
            }
            EngineError::LoginForm(what) => write!(f, "login form not found ({what})"),
            EngineError::Site(message) => write!(f, "error returned by the site: {message}"),
            EngineError::Redirect(location) => write!(f, "unexpected redirection to {location}"),
            EngineError::Parse(message) => write!(f, "unusable answer: {message}"),
            EngineError::NotTorrent => f.write_str(
                "the file received is not a valid .torrent (web page or unexpected content)",
            ),
            EngineError::NoDownloadLink => f.write_str("no download link found on the page"),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<TransportError> for EngineError {
    fn from(error: TransportError) -> Self {
        match error {
            TransportError::Dns(host) => EngineError::Dns(host),
            TransportError::Timeout => EngineError::Timeout,
            TransportError::Network(message) => EngineError::Network(message),
        }
    }
}

type Result<T> = std::result::Result<T, EngineError>;

fn parse_error(message: impl Into<String>) -> EngineError {
    EngineError::Parse(message.into())
}

/// A search request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub keywords: String,
    /// Newznab categories (4050 = PC/Games).
    pub categories: Vec<i64>,
}

/// A result of an indexer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Release {
    pub title: String,
    pub guid: String,
    pub download_url: Option<String>,
    pub magnet: Option<String>,
    pub info_url: Option<String>,
    pub info_hash: Option<String>,
    pub size: Option<i64>,
    pub seeders: Option<i64>,
    pub peers: Option<i64>,
    pub categories: Vec<i64>,
    /// Unix seconds.
    pub published: Option<i64>,
    pub files: Option<i64>,
    pub grabs: Option<i64>,
    pub download_volume_factor: f64,
    pub upload_volume_factor: f64,
}

impl Release {
    /// Leechers: peers that are not seeders.
    pub fn leechers(&self) -> Option<i64> {
        match (self.peers, self.seeders) {
            (Some(peers), Some(seeders)) => Some((peers - seeders).max(0)),
            (Some(peers), None) => Some(peers),
            _ => None,
        }
    }
}

/// What a download link gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadResult {
    Torrent(Vec<u8>),
    Magnet(String),
}

#[derive(Debug, Clone)]
struct CatMapping {
    tracker: String,
    newznab: i64,
    desc: String,
}

#[derive(Debug, Default)]
struct State {
    next_request: Option<Instant>,
    logged_in: bool,
}

/// A definition with the user's settings.
pub struct Indexer<T: Transport> {
    pub id: i64,
    pub name: String,
    pub definition: Arc<Definition>,
    settings: HashMap<String, String>,
    base_url: String,
    transport: T,
    delay: Duration,
    cats: Vec<CatMapping>,
    default_cats: Vec<String>,
    /// Hosts named by the definition besides the chosen address (`apiurl` settings).
    named_hosts: Vec<String>,
    state: Mutex<State>,
}

/// Hosts of the definition addresses and of its address settings (`apiurl`, `api-url`).
fn named_hosts(definition: &Definition, settings: &HashMap<String, String>) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if value.is_empty() || value.contains(char::is_whitespace) || !value.contains('.') {
            return;
        }
        let url = if value.contains("://") {
            value.to_owned()
        } else {
            format!("https://{value}")
        };
        if let Some(host) = urls::host(&url)
            && !hosts.contains(&host)
        {
            hosts.push(host);
        }
    };
    for link in definition.links.iter().chain(&definition.legacy_links) {
        push(link);
    }
    for field in &definition.settings {
        if field.kind == "text" && field.name.to_ascii_lowercase().contains("url") {
            push(
                settings
                    .get(&field.name)
                    .map_or(field.default.as_str(), String::as_str),
            );
        }
    }
    hosts
}

/// Magnet link of an info hash.
pub fn build_magnet(hash: &str, title: &str) -> String {
    let mut magnet = format!("magnet:?xt=urn:btih:{}", hash.trim());
    if !title.trim().is_empty() {
        magnet.push_str("&dn=");
        magnet.push_str(&query_escape(title.trim()));
    }
    magnet
}

/// Info hash of a magnet link.
pub fn magnet_hash(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let start = lower.find("urn:btih:")? + "urn:btih:".len();
    let hash: String = magnet[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    (hash.len() == 40 || hash.len() == 32).then_some(hash)
}

fn parse_bool(text: &str) -> bool {
    matches!(
        text.trim(),
        "1" | "t" | "T" | "TRUE" | "true" | "True" | "on" | "yes"
    )
}

/// Fields that may be missing without dropping the row.
const OPTIONAL_FIELDS: &[&str] = &[
    "imdb",
    "imdbid",
    "tmdbid",
    "rageid",
    "tvdbid",
    "tvmazeid",
    "traktid",
    "doubanid",
    "poster",
    "banner",
    "description",
    "genre",
];

struct SearchRequest {
    url: String,
    method: Method,
    form: Option<Vec<(String, String)>>,
    vars: Vars,
    path: SearchPath,
    headers: Vec<(String, String)>,
}

impl<T: Transport> Indexer<T> {
    /// `base_url` is the address chosen by the user (empty: the first link).
    pub fn new(
        id: i64,
        name: &str,
        definition: Arc<Definition>,
        settings: HashMap<String, String>,
        base_url: &str,
        transport: T,
    ) -> Self {
        let mut cats = Vec::new();
        let mut default_cats = Vec::new();
        for (tracker, name) in &definition.caps.categories {
            if let Some(newznab) = categories::by_name(name) {
                cats.push(CatMapping {
                    tracker: tracker.clone(),
                    newznab,
                    desc: String::new(),
                });
            }
        }
        for mapping in &definition.caps.category_mappings {
            let newznab = if mapping.cat.is_empty() {
                Some(0)
            } else {
                categories::by_name(&mapping.cat)
            };
            let Some(newznab) = newznab else {
                continue;
            };
            cats.push(CatMapping {
                tracker: mapping.id.clone(),
                newznab,
                desc: mapping.desc.clone(),
            });
            if mapping.default {
                default_cats.push(mapping.id.clone());
            }
        }
        let delay = Duration::from_secs_f64(definition.request_delay.clamp(0.5, 60.0));
        let named_hosts = named_hosts(&definition, &settings);
        Self {
            id,
            name: if name.trim().is_empty() {
                definition.name.clone()
            } else {
                name.to_owned()
            },
            definition,
            settings,
            base_url: base_url.trim().to_owned(),
            transport,
            delay,
            cats,
            default_cats,
            named_hosts,
            state: Mutex::new(State::default()),
        }
    }

    /// Removes the delay between requests (tests).
    pub fn without_delay(mut self) -> Self {
        self.delay = Duration::ZERO;
        self
    }

    /// Whether the site is a private tracker.
    pub fn is_private(&self) -> bool {
        self.definition.kind == "private"
    }

    /// Address in use (`ResolveSiteLink`).
    pub fn site_link(&self) -> String {
        if !self.base_url.is_empty() {
            let base = self.base_url.trim_end_matches('/');
            if self
                .definition
                .legacy_links
                .iter()
                .any(|l| l.trim_end_matches('/') == base)
            {
                return self.definition.links[0].clone();
            }
            return format!("{base}/");
        }
        self.definition.links[0].clone()
    }

    fn site_host(&self) -> String {
        urls::host(&self.site_link()).unwrap_or_default()
    }

    /// Whether a request may go to `host`: the chosen address, or a host that the definition
    /// itself names (an API on another domain, such as `apibay.org`).
    fn allowed_host(&self, site: &str, host: &str) -> bool {
        site.is_empty()
            || host.is_empty()
            || urls::same_site(site, host)
            || self
                .named_hosts
                .iter()
                .any(|named| urls::same_site(named, host))
    }

    fn resolve(&self, path: &str, base: Option<&str>) -> Result<String> {
        let site = self.site_link();
        let base = base.unwrap_or(&site);
        urls::resolve(base, path).ok_or_else(|| parse_error(format!("invalid address {path:?}")))
    }

    fn template(&self, text: &str, vars: &Vars) -> Result<String> {
        apply_template(text, vars, None).map_err(EngineError::Parse)
    }

    /// Base template variables (`GetBaseTemplateVariables`).
    fn base_vars(&self) -> Vars {
        let mut vars = Vars::new();
        vars.set_str(".Config.sitelink", self.site_link());
        vars.set_str(".True", "True");
        vars.set_null(".False");
        vars.set_str(".Today.Year", dates::year_of(dates::now()).to_string());
        for setting in &self.definition.settings {
            let key = format!(".Config.{}", setting.name);
            let value = self.settings.get(&setting.name);
            match setting.kind.as_str() {
                "text" | "password" => {
                    vars.set_str(
                        &key,
                        value.cloned().unwrap_or_else(|| setting.default.clone()),
                    );
                }
                "checkbox" => {
                    let raw = value.cloned().unwrap_or_else(|| setting.default.clone());
                    if parse_bool(&raw) {
                        vars.set_str(&key, ".True");
                    } else {
                        vars.set_null(&key);
                    }
                }
                "select" => {
                    let mut chosen = value
                        .filter(|v| !v.is_empty())
                        .cloned()
                        .unwrap_or_else(|| setting.default.clone());
                    if !setting.options.is_empty()
                        && !setting.options.iter().any(|(k, _)| *k == chosen)
                    {
                        let mut keys: Vec<&String> =
                            setting.options.iter().map(|(k, _)| k).collect();
                        keys.sort();
                        chosen = chosen
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| keys.get(index))
                            .or_else(|| keys.first())
                            .map(|k| (*k).clone())
                            .unwrap_or_default();
                    }
                    vars.set_str(&key, chosen);
                }
                "multi-select" => {
                    let list = match value.filter(|v| !v.is_empty()) {
                        Some(v) => v.split(',').map(str::to_owned).collect(),
                        None => setting.defaults.clone(),
                    };
                    vars.set(&key, Var::List(list));
                }
                _ => {}
            }
        }
        vars
    }

    fn headers(&self, headers: Option<&Headers>, vars: &Vars) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        for (name, values) in headers.into_iter().flatten() {
            if let Some(first) = values.first() {
                out.push((name.clone(), self.template(first, vars)?));
            }
        }
        Ok(out)
    }

    /// Sends one request, after the delay between requests of the definition.
    async fn send_once(&self, request: &HttpRequest) -> Result<HttpResponse> {
        let wait = {
            let mut state = self.state.lock().map_err(|_| parse_error("state"))?;
            let now = Instant::now();
            let start = state.next_request.filter(|t| *t > now).unwrap_or(now);
            state.next_request = Some(start + self.delay);
            start.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            self.transport.sleep(wait).await;
        }
        let mut request = request.clone();
        let mut headers = vec![
            ("User-Agent".to_owned(), USER_AGENT.to_owned()),
            (
                "Accept".to_owned(),
                "text/html,application/xhtml+xml,application/xml,application/json;q=0.9,*/*;q=0.8"
                    .to_owned(),
            ),
            (
                "Accept-Language".to_owned(),
                "en-US,en;q=0.9,fr;q=0.8".to_owned(),
            ),
        ];
        let cookie = self
            .settings
            .get("cookie")
            .map(|c| c.trim())
            .unwrap_or_default();
        if !cookie.is_empty()
            && self
                .definition
                .login
                .as_ref()
                .is_some_and(|l| l.method == "cookie")
        {
            headers.push(("Cookie".to_owned(), cookie.to_owned()));
        }
        for (name, value) in request.headers.drain(..) {
            headers.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
            headers.push((name, value));
        }
        request.headers = headers;
        Ok(self.transport.send(request).await?)
    }

    /// Sends a request and follows the redirections that stay on the site when `follow` is
    /// set (or the definition asks for it).
    async fn request(&self, request: HttpRequest, follow: bool) -> Result<HttpResponse> {
        let follow = follow || self.definition.follow_redirect;
        let mut request = request;
        let site = self.site_host();
        for _ in 0..=MAX_REDIRECTS {
            let target = urls::host(&request.url).unwrap_or_default();
            if !self.allowed_host(&site, &target) {
                return Err(EngineError::Redirect(target));
            }
            let response = self.send_once(&request).await?;
            if !follow || !response.is_redirect() {
                return Ok(response);
            }
            let location = response.header("location").unwrap_or_default().to_owned();
            if location.starts_with("magnet:") {
                return Ok(response);
            }
            let next = self.resolve(&location, Some(&request.url))?;
            if !matches!(response.status, 307 | 308) {
                request.method = Method::Get;
                request.form = None;
            }
            request.url = next;
        }
        Err(EngineError::Redirect("too many redirections".into()))
    }

    fn page_text(&self, response: &HttpResponse) -> String {
        self.transport
            .decode(&response.body, &self.definition.encoding)
    }

    fn is_cloudflare(response: &HttpResponse, body: &str) -> bool {
        let server = response
            .header("server")
            .unwrap_or_default()
            .to_ascii_lowercase();
        // Cloudflare also adds `/cdn-cgi/challenge-platform/` scripts to ordinary pages: only
        // markers of the challenge page itself count.
        let blocked = matches!(response.status, 403 | 503 | 429)
            && (server.contains("cloudflare")
                || server.contains("ddos-guard")
                || body.contains("<title>Attention Required! | Cloudflare</title>"));
        let marker = [
            "cf-browser-verification",
            "cf_chl_opt",
            "<title>Just a moment...</title>",
            "<title>DDoS-Guard</title>",
        ]
        .into_iter()
        .find(|marker| body.contains(marker));
        if blocked || marker.is_some() {
            tracing::debug!(
                status = response.status,
                %server,
                marker = marker.unwrap_or_default(),
                "anti-robot protection page"
            );
            return true;
        }
        false
    }

    fn encode_component(&self, text: &str) -> String {
        let encoding = self.definition.encoding.to_ascii_lowercase();
        if matches!(encoding.as_str(), "utf-8" | "utf8" | "") {
            query_escape(text)
        } else {
            query_escape_bytes(&self.transport.encode(text, &self.definition.encoding))
        }
    }

    fn map_categories(&self, query: &[i64]) -> Vec<String> {
        if query.is_empty() {
            return Vec::new();
        }
        let mut expanded: HashSet<i64> = HashSet::new();
        for &q in query {
            expanded.insert(q);
            if q < 100_000 && q % 1000 == 0 {
                for (id, _) in categories::STANDARD {
                    if id / 1000 == q / 1000 {
                        expanded.insert(*id);
                    }
                }
            }
        }
        let mut out: Vec<String> = Vec::new();
        for mapping in &self.cats {
            if expanded.contains(&mapping.newznab) && !out.contains(&mapping.tracker) {
                out.push(mapping.tracker.clone());
            }
        }
        out
    }

    fn tracker_categories(&self, value: &str, by_description: bool) -> Vec<i64> {
        let mut out = Vec::new();
        for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            for mapping in &self.cats {
                let key = if by_description {
                    &mapping.desc
                } else {
                    &mapping.tracker
                };
                if !key.is_empty()
                    && key.eq_ignore_ascii_case(part)
                    && !out.contains(&mapping.newznab)
                {
                    out.push(mapping.newznab);
                }
            }
        }
        out
    }

    fn query_vars(&self, query: &Query) -> Vars {
        let mut vars = self.base_vars();
        for key in [
            "Type",
            "Q",
            "Limit",
            "Offset",
            "Extended",
            "APIKey",
            "Genre",
            "Movie",
            "Year",
            "IMDBID",
            "IMDBIDShort",
            "TMDBID",
            "Series",
            "Ep",
            "Season",
            "TVDBID",
            "TVRageID",
            "TVMazeID",
            "TraktID",
            "DoubanID",
            "Episode",
            "Album",
            "Artist",
            "Label",
            "Track",
            "Author",
            "Title",
            "Publisher",
        ] {
            vars.set_null(&format!(".Query.{key}"));
        }
        vars.set_str(".Query.Type", "search");
        if !query.keywords.trim().is_empty() {
            vars.set_str(".Query.Q", query.keywords.trim());
        }
        vars
    }

    fn build_requests(&self, query: &Query) -> Result<Vec<SearchRequest>> {
        let search = &self.definition.search;
        let mut vars = self.query_vars(query);
        let mut mapped = self.map_categories(&query.categories);
        if mapped.is_empty() {
            mapped = self.default_cats.clone();
        }
        let keywords = vars.str(".Query.Q");
        vars.set_str(".Query.Keywords", keywords.clone());
        let filtered = apply_filters(&keywords, &search.keywords_filters, &vars)
            .map_err(EngineError::Parse)?;
        vars.set_str(".Keywords", filtered);
        let encode = |s: &str| query_escape(s);
        let mut requests = Vec::new();
        let mut seen = HashSet::new();
        for path in &search.paths {
            let mut path_vars = vars.clone();
            path_vars.set(".Categories", Var::List(mapped.clone()));
            if !path.categories.is_empty() && !mapped.is_empty() {
                let negate = path.categories[0] == "!";
                let (inter, except): (Vec<String>, Vec<String>) = mapped
                    .iter()
                    .cloned()
                    .partition(|c| path.categories.contains(c));
                let has = !inter.is_empty() != negate;
                if !has {
                    continue;
                }
                path_vars.set(
                    ".Categories",
                    Var::List(if negate { except } else { inter }),
                );
            }
            let expanded = apply_template(&path.path, &path_vars, Some(&encode))
                .map_err(EngineError::Parse)?
                .replace('+', "%20");
            let mut url = self.resolve(&expanded, None)?;
            let method = if path.method.eq_ignore_ascii_case("post") {
                Method::Post
            } else {
                Method::Get
            };
            let mut pairs: Vec<(String, String)> = Vec::new();
            let mut inputs = Vec::new();
            if path.inherit_inputs.unwrap_or(true) {
                inputs.extend(search.inputs.iter());
            }
            inputs.extend(path.inputs.iter());
            for (key, value) in inputs {
                if key == "$raw" {
                    let raw = apply_template(value, &path_vars, Some(&encode))
                        .map_err(EngineError::Parse)?;
                    for part in raw.split('&') {
                        let (k, v) = part.split_once('=').unwrap_or((part, ""));
                        if k.is_empty() {
                            continue;
                        }
                        pairs.push((
                            query_unescape(k).unwrap_or_else(|| k.to_owned()),
                            query_unescape(v).unwrap_or_else(|| v.to_owned()),
                        ));
                    }
                    continue;
                }
                let value = self.template(value, &path_vars)?;
                if !value.trim().is_empty() || search.allow_empty_inputs {
                    pairs.push((key.clone(), value));
                }
            }
            let mut form = None;
            if method == Method::Get && !pairs.is_empty() {
                let separator = if path.query_separator.is_empty() {
                    "&"
                } else {
                    &path.query_separator
                };
                let encoded: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| {
                        format!("{}={}", self.encode_component(k), self.encode_component(v))
                    })
                    .collect();
                url.push(if url.contains('?') { '&' } else { '?' });
                url.push_str(&encoded.join(separator));
            } else if method == Method::Post {
                form = Some(pairs);
            }
            if method == Method::Get && !seen.insert(url.clone()) {
                continue;
            }
            let headers = self.headers(search.headers.as_ref(), &path_vars)?;
            requests.push(SearchRequest {
                url,
                method,
                form,
                vars: path_vars,
                path: path.clone(),
                headers,
            });
        }
        Ok(requests)
    }

    /// Runs a search.
    pub async fn search(&self, query: &Query) -> Result<Vec<Release>> {
        self.ensure_login().await?;
        let requests = self.build_requests(query)?;
        let mut all = Vec::new();
        let mut first_error = None;
        for mut request in requests {
            let http = HttpRequest {
                method: request.method,
                url: request.url.clone(),
                headers: request.headers.clone(),
                form: request.form.clone(),
            };
            let follow = request.path.follow_redirect;
            let mut response = match self.request(http.clone(), follow).await {
                Ok(response) => response,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            if self.login_needed(&response) {
                self.set_logged_in(false);
                self.ensure_login().await?;
                response = match self.request(http, follow).await {
                    Ok(response) => response,
                    Err(error) => {
                        first_error.get_or_insert(error);
                        continue;
                    }
                };
            }
            match self.parse_response(&response, &mut request) {
                Ok(releases) => all.extend(releases),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if all.is_empty()
            && let Some(error) = first_error
        {
            return Err(error);
        }
        Ok(all)
    }

    /// Test search: PC categories without keywords, then with a common keyword (some sites
    /// return nothing without keywords). Returns the number of results.
    pub async fn test(&self) -> Result<usize> {
        let mut query = Query {
            keywords: String::new(),
            categories: vec![4000, 1000],
        };
        let mut releases = self.search(&query).await?;
        if releases.is_empty() {
            query.keywords = "2024".into();
            releases = self.search(&query).await?;
        }
        Ok(releases.len())
    }

    fn set_logged_in(&self, value: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.logged_in = value;
        }
    }

    fn logged_in(&self) -> bool {
        self.state.lock().map(|s| s.logged_in).unwrap_or(false)
    }

    fn check_errors(&self, dom: &mut Dom, blocks: &[ErrorBlock], vars: &Vars) -> Result<()> {
        for block in blocks {
            if block.selector.is_empty() {
                continue;
            }
            let Ok(Some(node)) = selector::query_selector(dom, DOCUMENT, &block.selector) else {
                continue;
            };
            let mut message = dom.text_content(node).trim().to_owned();
            if let Some(selector) = &block.message
                && let Ok(text) = self.handle_selector(selector, dom, DOCUMENT, vars, false)
                && !text.is_empty()
            {
                message = text;
            }
            return Err(EngineError::Site(message));
        }
        Ok(())
    }

    fn parse_response(
        &self,
        response: &HttpResponse,
        request: &mut SearchRequest,
    ) -> Result<Vec<Release>> {
        let content = self.page_text(response);
        if Self::is_cloudflare(response, &content) {
            return Err(EngineError::Cloudflare);
        }
        if response.is_redirect() {
            let location = response.header("location").unwrap_or_default();
            if location.to_ascii_lowercase().contains("login") {
                return Err(EngineError::SessionExpired);
            }
            return Err(EngineError::Redirect(location.to_owned()));
        }
        if !(200..300).contains(&response.status) {
            return Err(EngineError::Status(response.status));
        }
        let search = &self.definition.search;
        let vars = &mut request.vars;
        let response_kind = request
            .path
            .response
            .as_ref()
            .map(|r| r.kind.to_ascii_lowercase())
            .unwrap_or_default();
        let mut releases = Vec::new();

        if response_kind == "json" {
            if let Some(no_results) = request
                .path
                .response
                .as_ref()
                .map(|r| r.no_results_message.as_str())
                .filter(|m| !m.is_empty())
                && content.contains(no_results)
            {
                return Ok(Vec::new());
            }
            let parsed: Value =
                serde_json::from_str(&content).map_err(|_| parse_error("invalid JSON answer"))?;
            if let Some(count) = &search.rows.count
                && let Ok(value) = self.handle_json_selector(count, &parsed, vars, true)
                && value.trim().parse::<i64>().is_ok_and(|n| n < 1)
            {
                return Ok(Vec::new());
            }
            let row_selector = self.template(&search.rows.selector, vars)?;
            let rows = match json::rows(&parsed, &row_selector) {
                Ok(rows) => rows,
                Err(_) if search.rows.missing_attribute_equals_no_results => return Ok(Vec::new()),
                Err(error) => return Err(EngineError::Parse(error)),
            };
            for row in rows {
                let object = if search.rows.attribute.is_empty() {
                    row
                } else {
                    match json::select(row, &search.rows.attribute) {
                        Some(value) => value,
                        None => continue,
                    }
                };
                let items: Vec<&Value> = if search.rows.multiple {
                    match object {
                        Value::Array(items) => items.iter().collect(),
                        Value::Object(map) => {
                            let mut keys: Vec<&String> = map.keys().collect();
                            keys.sort();
                            keys.into_iter().filter_map(|k| map.get(k)).collect()
                        }
                        _ => Vec::new(),
                    }
                } else {
                    vec![object]
                };
                for item in items {
                    let mut get = |field: &SelectorBlock, required: bool, vars: &Vars| {
                        let parent = if field.selector.starts_with("..") {
                            row
                        } else {
                            item
                        };
                        self.handle_json_selector(field, parent, vars, required)
                    };
                    if let Some(release) = self.parse_fields(vars, &request.url, &mut get)? {
                        releases.push(release);
                    }
                }
            }
            return Ok(self.finish(releases));
        }

        let content = if search.preprocessing_filters.is_empty() {
            content
        } else {
            apply_filters(&content, &search.preprocessing_filters, vars)
                .map_err(EngineError::Parse)?
        };
        let mut dom = if response_kind == "xml" {
            Dom::parse_xml(&content)
        } else {
            Dom::parse_html(&content)
        };
        self.check_errors(&mut dom, &search.error, vars)?;
        let row_selector = self.template(&search.rows.selector, vars)?;
        let row_selector = row_selector.trim();
        let row_selector = row_selector
            .strip_prefix(":root")
            .map(str::trim)
            .unwrap_or(row_selector);
        let mut rows = selector::query_selector_all(&dom, DOCUMENT, row_selector)
            .map_err(EngineError::Parse)?;
        let after = search.rows.after;
        if after > 0 {
            let mut merged = Vec::new();
            let mut i = 0;
            while i < rows.len() {
                let current = rows[i];
                for j in 0..after {
                    if let Some(&next) = rows.get(i + 1 + j) {
                        let children = dom.children(next).to_vec();
                        dom.append_children(current, &children);
                    }
                }
                merged.push(current);
                i += after + 1;
            }
            rows = merged;
        }
        for row in rows {
            let mut get = |field: &SelectorBlock, required: bool, vars: &Vars| {
                self.handle_selector(field, &mut dom, row, vars, required)
            };
            let parsed = self.parse_fields(vars, &request.url, &mut get);
            let mut release = match parsed {
                Ok(Some(release)) => release,
                // Prowlarr skips the rows it cannot read
                Ok(None) | Err(_) => continue,
            };
            if release.published.is_none()
                && let Some(headers) = &search.rows.date_headers
            {
                let mut previous = dom.previous_element_sibling(row).or_else(|| {
                    dom.parent_element(row)
                        .and_then(|p| dom.previous_element_sibling(p))
                });
                while let Some(candidate) = previous {
                    if let Ok(value) =
                        self.handle_selector(headers, &mut dom, candidate, vars, true)
                    {
                        release.published = dates::from_unknown(&value, "", dates::now());
                        break;
                    }
                    previous = dom.previous_element_sibling(candidate).or_else(|| {
                        dom.parent_element(candidate)
                            .and_then(|p| dom.previous_element_sibling(p))
                    });
                }
            }
            releases.push(release);
        }
        Ok(self.finish(releases))
    }

    fn finish(&self, mut releases: Vec<Release>) -> Vec<Release> {
        for release in &mut releases {
            if release.magnet.is_none()
                && let Some(hash) = &release.info_hash
                && !self.is_private()
            {
                release.magnet = Some(build_magnet(hash, &release.title));
            }
            if release.info_hash.is_none()
                && let Some(magnet) = &release.magnet
            {
                release.info_hash = magnet_hash(magnet);
            }
            if release.guid.is_empty() {
                release.guid = release
                    .download_url
                    .clone()
                    .or_else(|| release.magnet.clone())
                    .or_else(|| release.info_url.clone())
                    .unwrap_or_else(|| release.title.clone());
            }
        }
        releases
    }

    /// Reads the fields of a row (`CardigannParser`). `None` when the row has no title.
    fn parse_fields(
        &self,
        vars: &mut Vars,
        search_url: &str,
        get: &mut dyn FnMut(&SelectorBlock, bool, &Vars) -> std::result::Result<String, String>,
    ) -> Result<Option<Release>> {
        let mut release = Release {
            download_volume_factor: 1.0,
            upload_volume_factor: 1.0,
            ..Release::default()
        };
        for (key, block) in &self.definition.search.fields {
            let mut parts = key.split('|');
            let name = parts.next().unwrap_or_default();
            let modifiers: Vec<&str> = parts.collect();
            let result_key = format!(".Result.{name}");
            let optional = OPTIONAL_FIELDS.contains(&key.as_str())
                || block.optional
                || modifiers.contains(&"optional");
            let mut value = get(block, !optional, vars);
            if let Ok(found) = &value
                && optional
                && found.trim().is_empty()
            {
                match apply_template(&block.default, vars, None) {
                    Ok(default) if !default.trim().is_empty() => value = Ok(default),
                    _ => {
                        vars.set_null(&result_key);
                        continue;
                    }
                }
            }
            let value = match value {
                Ok(value) => value,
                Err(error) => {
                    if !vars.contains(&result_key) || optional {
                        vars.set_null(&result_key);
                    }
                    if optional {
                        continue;
                    }
                    return Err(parse_error(format!("field {key}: {error}")));
                }
            };
            match self.apply_field(&mut release, name, value, &modifiers, search_url) {
                Ok(stored) => vars.set_str(&result_key, stored),
                Err(_) if optional => vars.set_null(&result_key),
                Err(error) => return Err(parse_error(format!("field {key}: {error}"))),
            }
        }
        Ok((!release.title.is_empty()).then_some(release))
    }

    fn apply_field(
        &self,
        release: &mut Release,
        name: &str,
        value: String,
        modifiers: &[&str],
        search_url: &str,
    ) -> Result<String> {
        let resolved = |v: &str| self.resolve(v, Some(search_url));
        Ok(match name {
            "download" => {
                if value.is_empty() {
                    release.download_url = None;
                    return Ok(String::new());
                }
                let value = if value.starts_with("magnet:") {
                    release.magnet = Some(value.clone());
                    value
                } else {
                    let url = resolved(&value)?;
                    release.download_url = Some(url.clone());
                    url
                };
                release.guid.clone_from(&value);
                value
            }
            "magnet" => {
                release.magnet = Some(value.clone());
                value
            }
            "infohash" => {
                release.info_hash = Some(value.clone());
                value
            }
            "details" => {
                let url = resolved(&value)?;
                release.info_url = Some(url.clone());
                url
            }
            "comments" => {
                if release.info_url.is_none()
                    && let Ok(url) = resolved(&value)
                {
                    release.info_url = Some(url);
                }
                value
            }
            "title" => {
                if modifiers.contains(&"append") {
                    release.title.push_str(&value);
                } else {
                    release.title = value;
                }
                release.title.clone()
            }
            "category" | "categorydesc" => {
                let found = self.tracker_categories(&value, name == "categorydesc");
                if !found.is_empty() {
                    if release.categories.is_empty() || modifiers.contains(&"noappend") {
                        release.categories = found;
                    } else {
                        for c in found {
                            if !release.categories.contains(&c) {
                                release.categories.push(c);
                            }
                        }
                    }
                }
                release
                    .categories
                    .iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            }
            "size" => {
                let size = get_bytes(&value);
                release.size = Some(size);
                size.to_string()
            }
            "leechers" => {
                let mut leechers = coerce_int(&value);
                if leechers >= 5_000_000 {
                    leechers = 0;
                }
                release.peers = Some(release.peers.unwrap_or(0) + leechers);
                leechers.to_string()
            }
            "seeders" => {
                let mut seeders = coerce_int(&value);
                if seeders >= 5_000_000 {
                    seeders = 0;
                }
                release.seeders = Some(seeders);
                release.peers = Some(release.peers.unwrap_or(0) + seeders);
                seeders.to_string()
            }
            "date" => match dates::from_unknown(&value, "", dates::now()) {
                // an unreadable date only affects the displayed age
                None => String::new(),
                Some(t) => {
                    release.published = Some(t);
                    dates::format_rfc1123z(t)
                }
            },
            "files" => {
                let files = coerce_int(&value);
                release.files = Some(files);
                files.to_string()
            }
            "grabs" => {
                let grabs = coerce_int(&value);
                release.grabs = Some(grabs);
                grabs.to_string()
            }
            "downloadvolumefactor" => {
                release.download_volume_factor = coerce_double(&value);
                value
            }
            "uploadvolumefactor" => {
                release.upload_volume_factor = coerce_double(&value);
                value
            }
            "imdb" | "imdbid" | "tmdbid" => long_from_string(&value).to_string(),
            _ => value,
        })
    }

    /// `CardigannBase.HandleSelector`.
    fn handle_selector(
        &self,
        block: &SelectorBlock,
        dom: &mut Dom,
        node: NodeId,
        vars: &Vars,
        required: bool,
    ) -> std::result::Result<String, String> {
        if let Some(text) = &block.text {
            let text = apply_template(text, vars, None)?;
            return apply_filters(&text, &block.filters, vars);
        }
        let mut selection = node;
        if !block.selector.is_empty() {
            let mut selector_text = apply_template(&block.selector, vars, None)?;
            let mut root = node;
            if let Some(rest) = selector_text.trim().strip_prefix(":root") {
                selector_text = rest.trim().to_owned();
                root = dom.root(node);
            }
            let compiled = Selector::compile(&selector_text)?;
            let found = if root == node && compiled.matches(dom, node) {
                Some(node)
            } else {
                compiled.query(dom, root)
            };
            match found {
                Some(found) => selection = found,
                None if required => {
                    return Err(format!("selector {selector_text:?} matches nothing"));
                }
                None => return Ok(String::new()),
            }
        }
        if !block.remove.is_empty()
            && let Ok(removed) = selector::query_selector_all(dom, selection, &block.remove)
        {
            for id in removed {
                dom.remove(id);
            }
        }
        let value = if !block.case.is_empty() {
            let mut found = None;
            for (case_selector, case_value) in &block.case {
                let matched = selector::matches(dom, selection, case_selector)?
                    || selector::query_selector(dom, selection, case_selector)?.is_some();
                if matched {
                    found = Some(apply_template(case_value, vars, None)?);
                    break;
                }
            }
            match found {
                Some(value) => value,
                None if required => return Err("no case of the selector matches".into()),
                None => return Ok(String::new()),
            }
        } else if !block.attribute.is_empty() {
            match dom.attr(selection, &block.attribute) {
                Some(value) => value.to_owned(),
                None if required => {
                    return Err(format!("attribute {:?} missing", block.attribute));
                }
                None => return Ok(String::new()),
            }
        } else {
            dom.text_content(selection)
        };
        apply_filters(value.trim(), &block.filters, vars)
    }

    /// `CardigannBase.HandleJsonSelector`.
    fn handle_json_selector(
        &self,
        block: &SelectorBlock,
        parent: &Value,
        vars: &Vars,
        required: bool,
    ) -> std::result::Result<String, String> {
        if let Some(text) = &block.text {
            let text = apply_template(text, vars, None)?;
            return apply_filters(&text, &block.filters, vars);
        }
        let mut value = String::new();
        let mut has = false;
        if !block.selector.is_empty() {
            let selector_text = apply_template(block.selector.trim_start_matches('.'), vars, None)?;
            let token = json::field_selector(parent, &selector_text)
                .and_then(|path| json::select(parent, &path));
            match token {
                Some(token) => {
                    value = json::to_text(token);
                    has = true;
                }
                None if required => {
                    return Err(format!("JSON selector {selector_text:?} matches nothing"));
                }
                None => return Ok(String::new()),
            }
        }
        if !block.case.is_empty() {
            let mut found = None;
            for (key, case_value) in &block.case {
                if (has && value == *key) || key == "*" {
                    found = Some(apply_template(case_value, vars, None)?);
                    break;
                }
            }
            match found {
                Some(found) => value = found,
                None if required => return Err("no JSON case matches".into()),
                None => return Ok(String::new()),
            }
        }
        apply_filters(value.trim(), &block.filters, vars)
    }

    /// Logs in when the definition requires it (`DoLogin`), for the methods that need no
    /// human: `post`, `form`, `cookie`, `get`, `oneurl`.
    pub async fn ensure_login(&self) -> Result<()> {
        let Some(login) = &self.definition.login else {
            return Ok(());
        };
        if self.logged_in() {
            return Ok(());
        }
        let vars = self.base_vars();
        let header_source = login
            .headers
            .as_ref()
            .or(self.definition.search.headers.as_ref());
        let mut headers = self.headers(header_source, &vars)?;
        headers.push(("Referer".to_owned(), self.site_link()));
        match login.method.as_str() {
            "cookie" => {
                if self
                    .settings
                    .get("cookie")
                    .is_none_or(|c| c.trim().is_empty())
                {
                    return Err(EngineError::CookieRequired);
                }
            }
            "post" => {
                let mut form = Vec::new();
                for (key, value) in &login.inputs {
                    form.retain(|(k, _): &(String, String)| k != key);
                    form.push((key.clone(), self.template(value, &vars)?));
                }
                let url = self.resolve(&self.template(&login.path, &vars)?, None)?;
                let mut headers = headers.clone();
                if !login.cookies.is_empty() {
                    headers.push(("Cookie".to_owned(), login.cookies.join("; ")));
                }
                let response = self
                    .request(
                        HttpRequest {
                            method: Method::Post,
                            url,
                            headers,
                            form: Some(form),
                        },
                        true,
                    )
                    .await?;
                self.login_errors(&response, &login.error)?;
            }
            "get" | "oneurl" => {
                let mut path = self.template(&login.path, &vars)?;
                if login.method == "get" {
                    let mut query = Vec::new();
                    for (key, value) in &login.inputs {
                        query.push(format!(
                            "{}={}",
                            query_escape(key),
                            query_escape(&self.template(value, &vars)?)
                        ));
                    }
                    if !query.is_empty() {
                        path.push(if path.contains('?') { '&' } else { '?' });
                        path.push_str(&query.join("&"));
                    }
                } else {
                    let one = login
                        .inputs
                        .iter()
                        .find(|(k, _)| k == "oneurl")
                        .map(|(_, v)| v.as_str())
                        .unwrap_or_default();
                    path.push_str(&self.template(one, &vars)?);
                }
                let url = self.resolve(&path, None)?;
                let response = self
                    .request(
                        HttpRequest {
                            method: Method::Get,
                            url,
                            headers: headers.clone(),
                            form: None,
                        },
                        true,
                    )
                    .await?;
                self.login_errors(&response, &login.error)?;
            }
            "form" => self.form_login(&vars, &headers).await?,
            "" => return Ok(()),
            other => return Err(EngineError::UnsupportedLogin(other.to_owned())),
        }
        if let Some(test) = &login.test
            && !test.path.is_empty()
        {
            let url = self.resolve(&self.template(&test.path, &vars)?, None)?;
            let response = self
                .request(
                    HttpRequest {
                        method: Method::Get,
                        url,
                        headers,
                        form: None,
                    },
                    true,
                )
                .await?;
            if Self::is_cloudflare(&response, &self.page_text(&response)) {
                return Err(EngineError::Cloudflare);
            }
            if self.login_needed(&response) {
                return Err(EngineError::LoginFailed);
            }
        }
        self.set_logged_in(true);
        Ok(())
    }

    async fn form_login(&self, vars: &Vars, headers: &[(String, String)]) -> Result<()> {
        let Some(login) = &self.definition.login else {
            return Ok(());
        };
        if login.captcha.is_some() {
            return Err(EngineError::Captcha);
        }
        let login_url = self.resolve(&self.template(&login.path, vars)?, None)?;
        let page = self
            .request(
                HttpRequest {
                    method: Method::Get,
                    url: login_url.clone(),
                    headers: headers.to_vec(),
                    form: None,
                },
                true,
            )
            .await?;
        let text = self.page_text(&page);
        if Self::is_cloudflare(&page, &text) {
            return Err(EngineError::Cloudflare);
        }
        let mut dom = Dom::parse_html(&text);
        let form_selector = if login.form.is_empty() {
            "form"
        } else {
            &login.form
        };
        let form = selector::query_selector(&dom, DOCUMENT, form_selector)
            .ok()
            .flatten()
            .ok_or_else(|| EngineError::LoginForm(form_selector.to_owned()))?;
        let mut pairs: Vec<(String, String)> = Vec::new();
        let set = |pairs: &mut Vec<(String, String)>, key: String, value: String| {
            pairs.retain(|(k, _)| *k != key);
            pairs.push((key, value));
        };
        for input in selector::query_selector_all(&dom, form, "input").unwrap_or_default() {
            let Some(name) = dom.attr(input, "name") else {
                continue;
            };
            if dom.attr(input, "disabled").is_some() {
                continue;
            }
            let kind = dom
                .attr(input, "type")
                .unwrap_or_default()
                .to_ascii_lowercase();
            if (kind == "checkbox" || kind == "radio") && dom.attr(input, "checked").is_none() {
                continue;
            }
            let value = dom.attr(input, "value").unwrap_or_default().to_owned();
            set(&mut pairs, name.to_owned(), value);
        }
        let mut submit = dom.attr(form, "action").unwrap_or_default().to_owned();
        if !login.submit_path.is_empty() {
            submit.clone_from(&login.submit_path);
        }
        for (key, value) in &login.inputs {
            let value = self.template(value, vars)?;
            let key = if login.selectors {
                let element = selector::query_selector(&dom, DOCUMENT, key)
                    .ok()
                    .flatten()
                    .ok_or_else(|| EngineError::LoginForm(key.clone()))?;
                dom.attr(element, "name").unwrap_or_default().to_owned()
            } else {
                key.clone()
            };
            set(&mut pairs, key, value);
        }
        for (key, block) in &login.selector_inputs {
            let value = self
                .handle_selector(block, &mut dom, DOCUMENT, vars, !block.optional)
                .map_err(EngineError::Parse)?;
            if block.optional && value.is_empty() {
                continue;
            }
            set(&mut pairs, key.clone(), value);
        }
        let mut query = Vec::new();
        for (key, block) in &login.get_selector_inputs {
            let value = self
                .handle_selector(block, &mut dom, DOCUMENT, vars, !block.optional)
                .map_err(EngineError::Parse)?;
            if block.optional && value.is_empty() {
                continue;
            }
            query.push(format!("{}={}", query_escape(key), query_escape(&value)));
        }
        if !query.is_empty() {
            submit.push(if submit.contains('?') { '&' } else { '?' });
            submit.push_str(&query.join("&"));
        }
        let submit_url = self.resolve(&submit, Some(&login_url))?;
        let mut headers = headers.to_vec();
        headers.retain(|(n, _)| !n.eq_ignore_ascii_case("referer"));
        headers.push(("Referer".to_owned(), login_url));
        let response = self
            .request(
                HttpRequest {
                    method: Method::Post,
                    url: submit_url,
                    headers,
                    form: Some(pairs),
                },
                true,
            )
            .await?;
        self.login_errors(&response, &login.error)
    }

    fn login_errors(&self, response: &HttpResponse, blocks: &[ErrorBlock]) -> Result<()> {
        if response.status == 401 {
            return Err(EngineError::Credentials);
        }
        let text = self.page_text(response);
        if Self::is_cloudflare(response, &text) {
            return Err(EngineError::Cloudflare);
        }
        if blocks.is_empty() {
            return Ok(());
        }
        let mut dom = Dom::parse_html(&text);
        self.check_errors(&mut dom, blocks, &self.base_vars())
    }

    /// `CheckIfLoginIsNeeded`.
    fn login_needed(&self, response: &HttpResponse) -> bool {
        let Some(login) = &self.definition.login else {
            return false;
        };
        if response.status >= 300 {
            return true;
        }
        if let Some(test) = &login.test
            && !test.selector.is_empty()
        {
            let content_type = response.header("content-type").unwrap_or_default();
            if content_type.is_empty() || content_type.contains("text/html") {
                let dom = Dom::parse_html(&self.page_text(response));
                if let Ok(found) = selector::query_selector_all(&dom, DOCUMENT, &test.selector) {
                    return found.is_empty();
                }
            }
        }
        false
    }

    /// Resolves a release link (download block, details page selectors, info hash) and
    /// fetches the `.torrent` file or returns the magnet link.
    pub async fn download(&self, link: &str) -> Result<DownloadResult> {
        if link.starts_with("magnet:") {
            return Ok(DownloadResult::Magnet(link.to_owned()));
        }
        self.ensure_login().await?;
        let mut vars = self.base_vars();
        if let Some(parts) = urls::parse(link) {
            vars.set_str(".DownloadUri.AbsoluteUri", link);
            vars.set_str(".DownloadUri.AbsolutePath", parts.path.clone());
            vars.set_str(".DownloadUri.Scheme", parts.scheme.clone());
            vars.set_str(".DownloadUri.Host", parts.host.clone());
            vars.set_str(".DownloadUri.Port", parts.port.clone());
            vars.set_str(".DownloadUri.PathAndQuery", parts.path_and_query());
            vars.set_str(
                ".DownloadUri.Query",
                format!("?{}", parts.query.clone().unwrap_or_default()),
            );
            for (key, value) in parts.query_pairs() {
                let key = format!(".DownloadUri.Query.{key}");
                if !vars.contains(&key) {
                    vars.set_str(&key, value);
                }
            }
        }
        let download = self.definition.download.as_ref();
        let header_source =
            download
                .and_then(|d| d.headers.as_ref())
                .or(self.definition.search.headers.as_ref());
        let headers = self.headers(header_source, &vars)?;
        let Some(download) = download else {
            return self.fetch_torrent(Method::Get, link, &headers).await;
        };
        let method = if download.method.eq_ignore_ascii_case("post") {
            Method::Post
        } else {
            Method::Get
        };
        let mut page: Option<String> = None;
        let fetch_page = |headers: Vec<(String, String)>| async move {
            self.request(
                HttpRequest {
                    method: Method::Get,
                    url: link.to_owned(),
                    headers,
                    form: None,
                },
                true,
            )
            .await
            .map(|response| self.page_text(&response))
        };
        if let Some(before) = &download.before {
            let mut before_path = before.path.clone();
            if let Some(path_selector) = &before.path_selector {
                let text = fetch_page(headers.clone()).await?;
                before_path = self.match_selector(&text, path_selector, &vars)?;
            }
            let mut url = self.resolve(&self.template(&before_path, &vars)?, Some(link))?;
            let mut form = Vec::new();
            for (key, value) in &before.inputs {
                form.retain(|(k, _): &(String, String)| k != key);
                form.push((key.clone(), self.template(value, &vars)?));
            }
            let before_method = if before.method.eq_ignore_ascii_case("post") {
                Method::Post
            } else {
                if !form.is_empty() {
                    let query: Vec<String> = form
                        .iter()
                        .map(|(k, v)| format!("{}={}", query_escape(k), query_escape(v)))
                        .collect();
                    url.push(if url.contains('?') { '&' } else { '?' });
                    url.push_str(&query.join("&"));
                    form.clear();
                }
                Method::Get
            };
            let response = self
                .request(
                    HttpRequest {
                        method: before_method,
                        url,
                        headers: headers.clone(),
                        form: (before_method == Method::Post).then_some(form),
                    },
                    true,
                )
                .await?;
            page = Some(self.page_text(&response));
        }
        if let Some(infohash) = &download.infohash
            && let (Some(hash_selector), Some(title_selector)) = (&infohash.hash, &infohash.title)
        {
            if !infohash.use_before_response || download.before.is_none() {
                page = None;
            }
            let text = match page.take() {
                Some(text) => text,
                None => fetch_page(headers.clone()).await?,
            };
            let hash = self
                .match_selector(&text, hash_selector, &vars)
                .ok()
                .filter(|h| !h.is_empty())
                .ok_or(EngineError::NoDownloadLink)?;
            let title = self
                .match_selector(&text, title_selector, &vars)
                .unwrap_or_default();
            return Ok(DownloadResult::Magnet(build_magnet(&hash, &title)));
        }
        if !download.selectors.is_empty() {
            // Like a browser following the link of the details page (some sites refuse a
            // download without it).
            let mut torrent_headers = headers.clone();
            if !torrent_headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("referer"))
            {
                torrent_headers.push(("Referer".to_owned(), link.to_owned()));
            }
            let mut last_error = None;
            for selector_field in &download.selectors {
                if !selector_field.use_before_response || download.before.is_none() {
                    page = None;
                }
                let text = match page.clone() {
                    Some(text) => text,
                    None => {
                        let text = fetch_page(headers.clone()).await?;
                        page = Some(text.clone());
                        text
                    }
                };
                let Ok(href) = self.match_selector(&text, selector_field, &vars) else {
                    continue;
                };
                if href.is_empty() {
                    continue;
                }
                let Ok(target) = self.resolve(&href, Some(link)) else {
                    continue;
                };
                if target.starts_with("magnet:") {
                    return Ok(DownloadResult::Magnet(target));
                }
                match self.fetch_torrent(method, &target, &torrent_headers).await {
                    Ok(result) => return Ok(result),
                    Err(error) => last_error = Some(error),
                }
            }
            return Err(last_error.unwrap_or(EngineError::NoDownloadLink));
        }
        self.fetch_torrent(method, link, &headers).await
    }

    /// Downloads a `.torrent` file. Redirections are followed to any host (the file itself
    /// may be served by another domain) but a redirection to a magnet link is returned.
    async fn fetch_torrent(
        &self,
        method: Method,
        link: &str,
        headers: &[(String, String)],
    ) -> Result<DownloadResult> {
        let mut request = HttpRequest {
            method,
            url: link.to_owned(),
            headers: headers.to_vec(),
            form: None,
        };
        for _ in 0..=MAX_REDIRECTS {
            let response = self.send_once(&request).await?;
            if let Some(location) = response.header("location")
                && (300..400).contains(&response.status)
            {
                if location.starts_with("magnet:") {
                    return Ok(DownloadResult::Magnet(location.to_owned()));
                }
                request.url = self.resolve(location, Some(&request.url))?;
                request.method = Method::Get;
                continue;
            }
            if !(200..300).contains(&response.status) {
                return Err(EngineError::Status(response.status));
            }
            let body = &response.body;
            if body.first() == Some(&b'd') {
                return Ok(DownloadResult::Torrent(body.clone()));
            }
            let text = String::from_utf8_lossy(body);
            if text.trim_start().starts_with("magnet:") {
                return Ok(DownloadResult::Magnet(text.trim().to_owned()));
            }
            return Err(EngineError::NotTorrent);
        }
        Err(EngineError::Redirect("too many redirections".into()))
    }

    fn match_selector(&self, page: &str, field: &SelectorField, vars: &Vars) -> Result<String> {
        let selector_text = self.template(&field.selector, vars)?;
        let dom = Dom::parse_html(page);
        let element =
            selector::query_selector(&dom, DOCUMENT, &selector_text).map_err(EngineError::Parse)?;
        let Some(element) = element else {
            return Ok(String::new());
        };
        let value = if field.attribute.is_empty() {
            dom.text_content(element)
        } else {
            dom.attr(element, &field.attribute)
                .ok_or_else(|| parse_error(format!("attribute {:?} missing", field.attribute)))?
                .to_owned()
        };
        apply_filters(&value, &field.filters, vars).map_err(EngineError::Parse)
    }
}
