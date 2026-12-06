//! Engine tests with a fake transport (ported from cinearr's `cardigann_test.go`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use super::definition::parse_definition;
use super::engine::*;

/// Runs a future that never waits on real I/O (the fake transport answers at once).
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

type Handler = Box<dyn Fn(&HttpRequest) -> Option<HttpResponse> + Send + Sync>;

#[derive(Clone)]
struct Fake {
    handler: Arc<Handler>,
    log: Arc<Mutex<Vec<HttpRequest>>>,
}

impl Fake {
    fn new(handler: impl Fn(&HttpRequest) -> Option<HttpResponse> + Send + Sync + 'static) -> Self {
        Self {
            handler: Arc::new(Box::new(handler)),
            log: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
    }
}

impl Transport for Fake {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = std::result::Result<HttpResponse, TransportError>> + Send {
        self.log.lock().unwrap().push(request.clone());
        let response = (self.handler)(&request).unwrap_or(HttpResponse {
            status: 404,
            headers: Vec::new(),
            body: b"not found".to_vec(),
        });
        async move { Ok(response) }
    }

    async fn sleep(&self, _duration: Duration) {}
}

fn ok(body: &str) -> Option<HttpResponse> {
    Some(HttpResponse {
        status: 200,
        headers: vec![("content-type".into(), "text/html".into())],
        body: body.as_bytes().to_vec(),
    })
}

fn redirect(location: &str) -> Option<HttpResponse> {
    Some(HttpResponse {
        status: 302,
        headers: vec![("location".into(), location.into())],
        body: Vec::new(),
    })
}

fn path_of(url: &str) -> String {
    super::urls::parse(url).map(|p| p.path).unwrap_or_default()
}

const HTML_DEFINITION: &str = r#"---
id: testtracker
name: Test Tracker
description: "HTML tracker used in tests"
language: fr-FR
type: public
encoding: UTF-8
links:
  - https://tracker.example/
caps:
  categorymappings:
    - {id: 4, cat: PC/Games, desc: "Jeux PC"}
    - {id: 7, cat: TV, desc: "Séries"}
  modes:
    search: [q]
settings:
  - name: sort
    type: select
    label: Tri
    default: seeders
    options:
      seeders: seeders
      time: created
search:
  paths:
    - path: "search/{{ .Keywords }}/"
  inputs:
    order: "{{ .Config.sort }}"
    cat: "{{ join .Categories \",\" }}"
  keywordsfilters:
    - name: re_replace
      args: ["\\s+", "."]
  rows:
    selector: table.list > tbody > tr:has(td.name)
  fields:
    category:
      selector: td.cat a
      attribute: href
      filters:
        - name: regexp
          args: "cat=(\\d+)"
    title:
      selector: td.name a:last-of-type
    details:
      selector: td.name a:last-of-type
      attribute: href
    download:
      selector: td.name a:last-of-type
      attribute: href
    size:
      selector: td.size
    seeders:
      selector: td.seeds
    leechers:
      selector: td.leech
    date:
      selector: td.date
      filters:
        - name: dateparse
          args: "2006-01-02 15:04"
    downloadvolumefactor:
      text: 0
    uploadvolumefactor:
      text: 1
download:
  selectors:
    - selector: a[href^="magnet:?"]
      attribute: href
"#;

const LIST_PAGE: &str = r#"<html><body><table class="list">
<tr><th>Cat</th><th>Name</th></tr>
<tr><td class="cat"><a href="/browse?cat=4">PC</a></td><td class="name"><a href="/c">x</a><a href="/t/1">Hades.v1.38-GRP</a></td><td class="size">2,5 Go</td><td class="seeds">1 234</td><td class="leech">12</td><td class="date">2024-03-01 12:30</td></tr>
<tr><td class="cat"><a href="/browse?cat=7">TV</a></td><td class="name"><a href="/t/2">Show.S01E01.720p</a></td><td class="size">700 MB</td><td class="seeds">5</td><td class="leech">1</td><td class="date">2024-03-02 08:00</td></tr>
</table></body></html>"#;

const DETAILS_PAGE: &str = r#"<html><body><h1>Hades</h1><a href="magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=Hades">Magnet</a></body></html>"#;

fn indexer(definition: &str, settings: &[(&str, &str)], fake: Fake) -> Indexer<Fake> {
    let definition = Arc::new(parse_definition(definition).unwrap());
    let settings: HashMap<String, String> = settings
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    Indexer::new(1, "", definition, settings, "", fake).without_delay()
}

#[test]
fn html_search_and_download() {
    let fake = Fake::new(|request| match path_of(&request.url).as_str() {
        p if p.starts_with("/search/") => ok(LIST_PAGE),
        "/t/1" => ok(DETAILS_PAGE),
        _ => None,
    });
    let indexer = indexer(HTML_DEFINITION, &[], fake.clone());
    let releases = block_on(indexer.search(&Query {
        keywords: "Hades 2020".into(),
        categories: vec![4050],
    }))
    .unwrap();
    let url = &fake.requests()[0].url;
    assert!(
        url.starts_with("https://tracker.example/search/Hades.2020/?"),
        "{url}"
    );
    assert!(
        url.contains("order=seeders") && url.contains("cat=4"),
        "{url}"
    );
    assert_eq!(releases.len(), 2);
    let first = &releases[0];
    assert_eq!(first.title, "Hades.v1.38-GRP");
    assert_eq!(first.seeders, Some(1234));
    assert_eq!(first.peers, Some(1246));
    assert_eq!(first.leechers(), Some(12));
    assert_eq!(first.size, Some((2.5 * f64::from(1 << 30)) as i64));
    assert_eq!(first.categories, [4050]);
    assert_eq!(
        first.download_url.as_deref(),
        Some("https://tracker.example/t/1")
    );
    assert_eq!(
        first.info_url.as_deref(),
        Some("https://tracker.example/t/1")
    );
    assert_eq!(first.published, Some(1_709_296_200));
    assert!(first.download_volume_factor.abs() < f64::EPSILON);
    let result = block_on(indexer.download("https://tracker.example/t/1")).unwrap();
    match result {
        DownloadResult::Magnet(magnet) => {
            assert!(magnet.starts_with("magnet:?xt=urn:btih:0123456789ABCDEF"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn torrent_link_of_the_details_page_is_fetched_with_a_referer() {
    let definition = HTML_DEFINITION.replace(
        "    - selector: a[href^=\"magnet:?\"]",
        "    - selector: a.dl",
    );
    let details =
        r#"<html><body><a class="dl btn" href="/get/1">Download .torrent</a></body></html>"#;
    let with_referer = Fake::new(move |request| match path_of(&request.url).as_str() {
        "/t/1" => ok(details),
        "/get/1" => {
            let referer = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
                .map(|(_, value)| value.as_str());
            if referer == Some("https://tracker.example/t/1") {
                Some(HttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: b"d8:announce3:urle".to_vec(),
                })
            } else {
                Some(HttpResponse {
                    status: 403,
                    headers: Vec::new(),
                    body: b"Access denied".to_vec(),
                })
            }
        }
        _ => None,
    });
    let site = indexer(&definition, &[], with_referer);
    assert_eq!(
        block_on(site.download("https://tracker.example/t/1")),
        Ok(DownloadResult::Torrent(b"d8:announce3:urle".to_vec()))
    );

    // The refusal of the site is reported, not a missing link.
    let refused = Fake::new(move |request| match path_of(&request.url).as_str() {
        "/t/1" => ok(details),
        "/get/1" => Some(HttpResponse {
            status: 403,
            headers: Vec::new(),
            body: Vec::new(),
        }),
        _ => None,
    });
    let site = indexer(&definition, &[], refused);
    assert_eq!(
        block_on(site.download("https://tracker.example/t/1")),
        Err(EngineError::Status(403))
    );
}

const JSON_DEFINITION: &str = r#"---
id: jsontracker
name: JSON Tracker
type: public
links:
  - https://json.example/
caps:
  categories:
    games: PC/Games
  modes:
    search: [q]
search:
  paths:
    - path: api/list.json
      response:
        type: json
  inputs:
    query_term: "{{ .Keywords }}"
  rows:
    selector: data.games
    attribute: torrents
    multiple: true
  fields:
    category:
      text: games
    title_base:
      selector: ..title
    quality:
      selector: edition
    title:
      text: "{{ .Result.title_base }} {{ .Result.quality }}"
    infohash:
      selector: hash
    size:
      selector: size
    seeders:
      selector: seeds
    leechers:
      selector: peers
    date:
      selector: date_uploaded_unix
"#;

#[test]
fn json_search() {
    let fake = Fake::new(|request| {
        if !request.url.contains("query_term=Hades") {
            return ok(r#"{"data":{"games":[]}}"#);
        }
        ok(r#"{"data":{"games":[{"title":"Hades","torrents":[
            {"edition":"GOG","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","size":"1.85 GB","seeds":100,"peers":5,"date_uploaded_unix":1700000000},
            {"edition":"Repack","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","size":"5.2 GB","seeds":40,"peers":2,"date_uploaded_unix":1700000100}]}]}}"#)
    });
    let indexer = indexer(JSON_DEFINITION, &[], fake);
    let releases = block_on(indexer.search(&Query {
        keywords: "Hades".into(),
        categories: vec![4050],
    }))
    .unwrap();
    assert_eq!(releases.len(), 2);
    assert_eq!(releases[1].title, "Hades Repack");
    assert_eq!(releases[1].seeders, Some(40));
    assert_eq!(releases[1].categories, [4050]);
    assert!(releases[1].magnet.as_deref().unwrap().contains("BBBB"));
    assert_eq!(releases[0].published, Some(1_700_000_000));
    assert_eq!(
        releases[0].info_hash.as_deref(),
        Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
    );
}

#[test]
fn api_on_a_domain_named_by_the_definition() {
    let definition = JSON_DEFINITION
        .replace(
            "caps:\n",
            "settings:\n  - name: apiurl\n    type: text\n    label: API URL\n    default: api.other.example\ncaps:\n",
        )
        .replace(
            "    - path: api/list.json",
            "    - path: \"https://{{ .Config.apiurl }}/list.json\"",
        );
    let fake = Fake::new(|request| {
        if request
            .url
            .starts_with("https://api.other.example/list.json")
        {
            ok(r#"{"data":{"games":[]}}"#)
        } else if request.url.contains("api.mirror.example") {
            redirect("https://evil.example/")
        } else {
            None
        }
    });
    let site = indexer(&definition, &[], fake.clone());
    assert_eq!(block_on(site.search(&Query::default())), Ok(Vec::new()));
    // The value chosen by the user replaces the default; other domains stay refused.
    let mirror = indexer(&definition, &[("apiurl", "api.mirror.example")], fake);
    assert!(matches!(
        block_on(mirror.search(&Query::default())),
        Err(EngineError::Redirect(_))
    ));
}

const LOGIN_DEFINITION: &str = r#"---
id: privatetracker
name: Private Tracker
type: private
links:
  - https://private.example/
caps:
  categorymappings:
    - {id: 4, cat: PC/Games}
settings:
  - name: username
    type: text
    label: Username
  - name: password
    type: password
    label: Password
login:
  path: login.php
  method: form
  form: form#login
  inputs:
    user: "{{ .Config.username }}"
    pass: "{{ .Config.password }}"
  error:
    - selector: div.error
  test:
    path: index.php
    selector: a[href="logout.php"]
search:
  paths:
    - path: browse.php
  inputs:
    q: "{{ .Keywords }}"
  rows:
    selector: tr.torrent
  fields:
    title:
      selector: a.name
    download:
      selector: a.dl
      attribute: href
    seeders:
      selector: td.s
"#;

#[test]
fn form_login_then_search() {
    let fake = Fake::new(|request| match path_of(&request.url).as_str() {
        "/login.php" if request.form.is_none() => ok(
            r#"<form id="login" action="takelogin.php"><input name="token" value="abc"><input type="checkbox" name="remember"><input name="user"></form>"#,
        ),
        "/takelogin.php" => {
            let form = request.form.clone().unwrap_or_default();
            let good = form.contains(&("user".into(), "alice".into()))
                && form.contains(&("pass".into(), "secret".into()))
                && form.contains(&("token".into(), "abc".into()))
                && !form.iter().any(|(k, _)| k == "remember");
            if good {
                redirect("/index.php")
            } else {
                ok(r#"<div class="error">Wrong password</div>"#)
            }
        }
        "/index.php" => ok(r#"<a href="logout.php">Logout</a>"#),
        "/browse.php" => ok(
            r#"<a href="logout.php">Logout</a><table><tr class="torrent"><td><a class="name">Game.One</a><a class="dl" href="dl.php?id=1">dl</a></td><td class="s">3</td></tr></table>"#,
        ),
        _ => None,
    });
    let indexer = indexer(
        LOGIN_DEFINITION,
        &[("username", "alice"), ("password", "secret")],
        fake.clone(),
    );
    let releases = block_on(indexer.search(&Query {
        keywords: "game".into(),
        categories: vec![],
    }))
    .unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(
        releases[0].download_url.as_deref(),
        Some("https://private.example/dl.php?id=1")
    );
    assert!(indexer.is_private());
    // private trackers get no magnet built from a hash
    assert!(releases[0].magnet.is_none());
    let paths: Vec<String> = fake.requests().iter().map(|r| path_of(&r.url)).collect();
    assert_eq!(
        paths,
        [
            "/login.php",
            "/takelogin.php",
            "/index.php",
            "/index.php",
            "/browse.php"
        ]
    );

    let wrong = indexer_with_bad_password();
    assert_eq!(
        block_on(wrong.search(&Query::default())),
        Err(EngineError::Site("Wrong password".into()))
    );
}

fn indexer_with_bad_password() -> Indexer<Fake> {
    let fake = Fake::new(|request| match path_of(&request.url).as_str() {
        "/login.php" => ok(r#"<form id="login" action="takelogin.php"></form>"#),
        "/takelogin.php" => ok(r#"<div class="error">Wrong password</div>"#),
        _ => None,
    });
    indexer(
        LOGIN_DEFINITION,
        &[("username", "alice"), ("password", "bad")],
        fake,
    )
}

#[test]
fn protections_and_foreign_redirections() {
    let cloudflare = Fake::new(|_| {
        Some(HttpResponse {
            status: 403,
            headers: vec![("server".into(), "cloudflare".into())],
            body: b"<title>Just a moment...</title>".to_vec(),
        })
    });
    let indexer_cf = indexer(HTML_DEFINITION, &[], cloudflare);
    assert_eq!(
        block_on(indexer_cf.search(&Query::default())),
        Err(EngineError::Cloudflare)
    );

    let elsewhere = Fake::new(|request| {
        if request.url.contains("tracker.example") {
            redirect("https://evil.example/phish")
        } else {
            ok("never")
        }
    });
    let definition = HTML_DEFINITION.replace(
        "    - path: \"search/{{ .Keywords }}/\"",
        "    - path: \"search/{{ .Keywords }}/\"\n      followredirect: true",
    );
    let indexer_redirect = indexer(&definition, &[], elsewhere.clone());
    assert_eq!(
        block_on(indexer_redirect.search(&Query::default())),
        Err(EngineError::Redirect("evil.example".into()))
    );
    assert_eq!(elsewhere.requests().len(), 1);

    let cookie_definition = LOGIN_DEFINITION.replace("  method: form\n", "  method: cookie\n");
    let no_cookie = indexer(&cookie_definition, &[], Fake::new(|_| None));
    assert_eq!(
        block_on(no_cookie.search(&Query::default())),
        Err(EngineError::CookieRequired)
    );
}

#[test]
fn torrent_files_follow_redirections_anywhere() {
    let fake = Fake::new(|request| match request.url.as_str() {
        "https://tracker.example/get/1" => redirect("https://files.example/1.torrent"),
        "https://files.example/1.torrent" => Some(HttpResponse {
            status: 200,
            headers: Vec::new(),
            body: b"d8:announce3:urle".to_vec(),
        }),
        "https://tracker.example/get/2" => redirect("magnet:?xt=urn:btih:abc"),
        "https://tracker.example/get/3" => ok("<html>login</html>"),
        _ => None,
    });
    let definition = HTML_DEFINITION
        .split("\ndownload:\n")
        .next()
        .unwrap()
        .to_owned();
    let indexer = indexer(&definition, &[], fake);
    assert_eq!(
        block_on(indexer.download("https://tracker.example/get/1")),
        Ok(DownloadResult::Torrent(b"d8:announce3:urle".to_vec()))
    );
    assert_eq!(
        block_on(indexer.download("https://tracker.example/get/2")),
        Ok(DownloadResult::Magnet("magnet:?xt=urn:btih:abc".into()))
    );
    assert_eq!(
        block_on(indexer.download("https://tracker.example/get/3")),
        Err(EngineError::NotTorrent)
    );
    assert_eq!(
        magnet_hash("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x").as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
}
