//! Cardigann definition (`CardigannDefinition` of Prowlarr, schema version 12).

use serde::Serialize;

use super::yaml::{self, Node};

/// Ordered string pairs (inputs, `case`, select options), duplicates kept.
pub type Ordered = Vec<(String, String)>;

/// Request headers: `name: value` or `name: [value]`.
pub type Headers = Vec<(String, Vec<String>)>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Definition {
    pub id: String,
    pub name: String,
    pub description: String,
    /// `public`, `semi-private` or `private`.
    pub kind: String,
    pub language: String,
    pub encoding: String,
    pub request_delay: f64,
    pub links: Vec<String>,
    pub legacy_links: Vec<String>,
    pub follow_redirect: bool,
    pub test_link_torrent: Option<bool>,
    pub settings: Vec<SettingsField>,
    pub caps: Caps,
    pub login: Option<Login>,
    pub search: Search,
    pub download: Option<Download>,
}

/// Names of the text settings that hold secrets in the Prowlarr definitions.
const SECRET_SETTINGS: &[&str] = &[
    "password",
    "pass",
    "apikey",
    "api_key",
    "cookie",
    "passkey",
    "rsskey",
    "pin",
    "2facode",
    "2fa_code",
    "alt2fatoken",
    "staffpass",
    "passan",
    "csrf_token",
    "token",
];

/// A user setting declared by the definition.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsField {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub default: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub defaults: Vec<String>,
    /// Select options: value, label.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Ordered,
}

impl SettingsField {
    /// Whether the value is a secret kept in the Windows Credential Manager.
    pub fn is_secret(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        self.kind == "password" || SECRET_SETTINGS.contains(&name.as_str())
    }

    /// Fields with no value: help texts.
    pub fn is_info(&self) -> bool {
        self.kind.starts_with("info")
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CategoryMapping {
    pub id: String,
    pub cat: String,
    pub desc: String,
    pub default: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Caps {
    pub categories: Ordered,
    pub category_mappings: Vec<CategoryMapping>,
    pub modes: Vec<(String, Vec<String>)>,
    pub allow_raw_search: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Captcha {
    pub kind: String,
    pub selector: String,
    pub input: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Login {
    pub path: String,
    pub submit_path: String,
    pub cookies: Vec<String>,
    pub method: String,
    pub form: String,
    pub selectors: bool,
    pub inputs: Ordered,
    pub selector_inputs: Vec<(String, SelectorBlock)>,
    pub get_selector_inputs: Vec<(String, SelectorBlock)>,
    pub error: Vec<ErrorBlock>,
    pub test: Option<PageTest>,
    pub captcha: Option<Captcha>,
    pub headers: Option<Headers>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ErrorBlock {
    pub path: String,
    pub selector: String,
    pub message: Option<SelectorBlock>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectorBlock {
    pub selector: String,
    pub optional: bool,
    pub default: String,
    pub text: Option<String>,
    pub attribute: String,
    pub remove: String,
    pub filters: Vec<Filter>,
    pub case: Ordered,
}

/// A filter and its arguments (a scalar argument is a one-element list).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub name: String,
    pub args: Vec<String>,
}

impl Filter {
    pub fn arg(&self) -> &str {
        self.args.first().map(String::as_str).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageTest {
    pub path: String,
    pub selector: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Search {
    pub paths: Vec<SearchPath>,
    pub headers: Option<Headers>,
    pub keywords_filters: Vec<Filter>,
    pub allow_empty_inputs: bool,
    pub inputs: Ordered,
    pub error: Vec<ErrorBlock>,
    pub preprocessing_filters: Vec<Filter>,
    pub rows: Rows,
    pub fields: Vec<(String, SelectorBlock)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rows {
    pub selector: String,
    pub optional: bool,
    pub attribute: String,
    pub remove: String,
    pub filters: Vec<Filter>,
    pub after: usize,
    pub date_headers: Option<SelectorBlock>,
    pub count: Option<SelectorBlock>,
    pub multiple: bool,
    pub missing_attribute_equals_no_results: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchPath {
    pub path: String,
    pub method: String,
    pub inputs: Ordered,
    pub query_separator: String,
    pub categories: Vec<String>,
    pub inherit_inputs: Option<bool>,
    pub follow_redirect: bool,
    pub response: Option<Response>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    pub kind: String,
    pub no_results_message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectorField {
    pub selector: String,
    pub attribute: String,
    pub use_before_response: bool,
    pub filters: Vec<Filter>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Before {
    pub path: String,
    pub method: String,
    pub inputs: Ordered,
    pub path_selector: Option<SelectorField>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Infohash {
    pub hash: Option<SelectorField>,
    pub title: Option<SelectorField>,
    pub use_before_response: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Download {
    pub selectors: Vec<SelectorField>,
    pub method: String,
    pub before: Option<Before>,
    pub infohash: Option<Infohash>,
    pub headers: Option<Headers>,
}

fn ordered(node: Option<&Node>) -> Ordered {
    node.map(|n| {
        n.entries()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
            .collect()
    })
    .unwrap_or_default()
}

fn headers(node: Option<&Node>) -> Option<Headers> {
    let node = node?;
    if !matches!(node, Node::Map(_)) {
        return None;
    }
    Some(
        node.entries()
            .iter()
            .map(|(k, v)| (k.clone(), v.strings()))
            .collect(),
    )
}

fn filters(node: Option<&Node>) -> Vec<Filter> {
    node.map(|n| {
        n.as_list()
            .into_iter()
            .filter_map(|f| {
                let name = f.str_of("name");
                (!name.is_empty()).then(|| Filter {
                    name,
                    args: f.get("args").map(Node::strings).unwrap_or_default(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

fn selector_block(node: &Node) -> SelectorBlock {
    SelectorBlock {
        selector: node.str_of("selector"),
        optional: node.bool_of("optional"),
        default: node.str_of("default"),
        text: node.get("text").and_then(Node::as_str).map(str::to_owned),
        attribute: node.str_of("attribute"),
        remove: node.str_of("remove"),
        filters: filters(node.get("filters")),
        case: ordered(node.get("case")),
    }
}

fn selector_field(node: &Node) -> SelectorField {
    SelectorField {
        selector: node.str_of("selector"),
        attribute: node.str_of("attribute"),
        use_before_response: node.bool_of("usebeforeresponse"),
        filters: filters(node.get("filters")),
    }
}

fn error_blocks(node: Option<&Node>) -> Vec<ErrorBlock> {
    node.map(|n| {
        n.as_list()
            .into_iter()
            .map(|e| ErrorBlock {
                path: e.str_of("path"),
                selector: e.str_of("selector"),
                message: e
                    .get("message")
                    .filter(|m| !m.is_null())
                    .map(selector_block),
            })
            .collect()
    })
    .unwrap_or_default()
}

fn selector_map(node: Option<&Node>) -> Vec<(String, SelectorBlock)> {
    node.map(|n| {
        n.entries()
            .iter()
            .map(|(k, v)| (k.clone(), selector_block(v)))
            .collect()
    })
    .unwrap_or_default()
}

fn present(node: Option<&Node>) -> Option<&Node> {
    node.filter(|n| !n.is_null())
}

fn number(node: &Node, key: &str) -> f64 {
    node.str_of(key).trim().parse().unwrap_or(0.0)
}

/// Reads a definition and applies Prowlarr's clean-up (default credentials settings, default
/// encoding, single search path, links ending with `/`).
pub fn parse_definition(data: &str) -> Result<Definition, String> {
    let root = yaml::parse(data).map_err(|e| e.to_string())?;
    if !matches!(root, Node::Map(_)) {
        return Err("the definition is not a mapping".into());
    }
    let id = root.str_of("id");
    if id.trim().is_empty() {
        return Err("the definition has no id".into());
    }
    let mut links = root.get("links").map(Node::strings).unwrap_or_default();
    if links.is_empty() {
        return Err(format!("the definition {id} has no links"));
    }
    for link in &mut links {
        if !link.ends_with('/') {
            link.push('/');
        }
    }
    let settings = match present(root.get("settings")) {
        None => vec![
            SettingsField {
                name: "username".into(),
                kind: "text".into(),
                label: "Username".into(),
                ..SettingsField::default()
            },
            SettingsField {
                name: "password".into(),
                kind: "password".into(),
                label: "Password".into(),
                ..SettingsField::default()
            },
        ],
        Some(list) => list
            .as_list()
            .into_iter()
            .map(|s| SettingsField {
                name: s.str_of("name"),
                kind: s.str_of("type"),
                label: s.str_of("label"),
                default: s.str_of("default"),
                defaults: s.get("defaults").map(Node::strings).unwrap_or_default(),
                options: ordered(s.get("options")),
            })
            .filter(|s| !s.name.is_empty())
            .collect(),
    };
    let caps_node = root.get("caps").cloned().unwrap_or_default();
    let caps = Caps {
        categories: ordered(caps_node.get("categories")),
        category_mappings: caps_node
            .get("categorymappings")
            .map(|n| {
                n.as_list()
                    .into_iter()
                    .map(|m| CategoryMapping {
                        id: m.str_of("id"),
                        cat: m.str_of("cat"),
                        desc: m.str_of("desc"),
                        default: m.bool_of("default"),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        modes: caps_node
            .get("modes")
            .map(|n| {
                n.entries()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.strings()))
                    .collect()
            })
            .unwrap_or_default(),
        allow_raw_search: caps_node.bool_of("allowrawsearch"),
    };
    let login = present(root.get("login")).map(|l| Login {
        path: l.str_of("path"),
        submit_path: l.str_of("submitpath"),
        cookies: l.get("cookies").map(Node::strings).unwrap_or_default(),
        method: l.str_of("method"),
        form: l.str_of("form"),
        selectors: l.bool_of("selectors"),
        inputs: ordered(l.get("inputs")),
        selector_inputs: selector_map(l.get("selectorinputs")),
        get_selector_inputs: selector_map(l.get("getselectorinputs")),
        error: error_blocks(l.get("error")),
        test: present(l.get("test")).map(|t| PageTest {
            path: t.str_of("path"),
            selector: t.str_of("selector"),
        }),
        captcha: present(l.get("captcha")).map(|c| Captcha {
            kind: c.str_of("type"),
            selector: c.str_of("selector"),
            input: c.str_of("input"),
        }),
        headers: headers(l.get("headers")),
    });
    let search_node = root.get("search").cloned().unwrap_or_default();
    let mut paths: Vec<SearchPath> = search_node
        .get("paths")
        .map(|n| {
            n.as_list()
                .into_iter()
                .map(|p| SearchPath {
                    path: p.str_of("path"),
                    method: p.str_of("method"),
                    inputs: ordered(p.get("inputs")),
                    query_separator: p.str_of("queryseparator"),
                    categories: p.get("categories").map(Node::strings).unwrap_or_default(),
                    inherit_inputs: present(p.get("inheritinputs")).map(Node::is_true),
                    follow_redirect: p.bool_of("followredirect"),
                    response: present(p.get("response")).map(|r| Response {
                        kind: r.str_of("type"),
                        no_results_message: r.str_of("noResultsMessage"),
                    }),
                })
                .collect()
        })
        .unwrap_or_default();
    let single_path = search_node.str_of("path");
    if !single_path.is_empty() && paths.is_empty() {
        paths.push(SearchPath {
            path: single_path,
            ..SearchPath::default()
        });
    }
    let rows_node = search_node.get("rows").cloned().unwrap_or_default();
    let search = Search {
        paths,
        headers: headers(search_node.get("headers")),
        keywords_filters: filters(search_node.get("keywordsfilters")),
        allow_empty_inputs: search_node.bool_of("allowEmptyInputs"),
        inputs: ordered(search_node.get("inputs")),
        error: error_blocks(search_node.get("error")),
        preprocessing_filters: filters(search_node.get("preprocessingfilters")),
        rows: Rows {
            selector: rows_node.str_of("selector"),
            optional: rows_node.bool_of("optional"),
            attribute: rows_node.str_of("attribute"),
            remove: rows_node.str_of("remove"),
            filters: filters(rows_node.get("filters")),
            after: number(&rows_node, "after").max(0.0) as usize,
            date_headers: present(rows_node.get("dateheaders")).map(selector_block),
            count: present(rows_node.get("count")).map(selector_block),
            multiple: rows_node.bool_of("multiple"),
            missing_attribute_equals_no_results: rows_node
                .bool_of("missingAttributeEqualsNoResults"),
        },
        fields: selector_map(search_node.get("fields")),
    };
    let download = present(root.get("download")).map(|d| Download {
        selectors: d
            .get("selectors")
            .map(|n| n.as_list().into_iter().map(selector_field).collect())
            .unwrap_or_default(),
        method: d.str_of("method"),
        before: present(d.get("before")).map(|b| Before {
            path: b.str_of("path"),
            method: b.str_of("method"),
            inputs: ordered(b.get("inputs")),
            path_selector: present(b.get("pathselector")).map(selector_field),
        }),
        infohash: present(d.get("infohash")).map(|i| Infohash {
            hash: present(i.get("hash")).map(selector_field),
            title: present(i.get("title")).map(selector_field),
            use_before_response: i.bool_of("usebeforeresponse"),
        }),
        headers: headers(d.get("headers")),
    });
    let encoding = root.str_of("encoding");
    Ok(Definition {
        id,
        name: root.str_of("name"),
        description: root.str_of("description"),
        kind: root.str_of("type"),
        language: root.str_of("language"),
        encoding: if encoding.is_empty() {
            "UTF-8".into()
        } else {
            encoding
        },
        request_delay: number(&root, "requestDelay"),
        links,
        legacy_links: root
            .get("legacylinks")
            .map(Node::strings)
            .unwrap_or_default(),
        follow_redirect: root.bool_of("followredirect"),
        test_link_torrent: present(root.get("testlinktorrent")).map(Node::is_true),
        settings,
        caps,
        login,
        search,
        download,
    })
}

impl Definition {
    /// Whether the site lists games (PC or console): at least one of its categories maps to
    /// the Newznab ranges 4000–4999 (PC) or 1000–1999 (Console).
    pub fn has_games(&self) -> bool {
        let is_game = |name: &str| {
            super::categories::by_name(name)
                .is_some_and(|id| (1000..2000).contains(&id) || (4000..5000).contains(&id))
        };
        self.caps.categories.iter().any(|(_, cat)| is_game(cat))
            || self
                .caps
                .category_mappings
                .iter()
                .any(|mapping| is_game(&mapping.cat))
    }

    /// Settings holding secrets (passwords, API keys, cookies...).
    pub fn secret_fields(&self) -> Vec<&str> {
        self.settings
            .iter()
            .filter(|s| s.is_secret())
            .map(|s| s.name.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFINITION: &str = r#"---
id: testtracker
name: Test Tracker
description: "Test site"
language: fr-FR
type: private
encoding: windows-1252
requestDelay: 2.5
links:
  - https://test.example
legacylinks:
  - https://old.example/
caps:
  categorymappings:
    - {id: 4, cat: PC/Games, desc: "Jeux PC"}
    - {id: 7, cat: TV, desc: "Séries", default: true}
  modes:
    search: [q]
settings:
  - name: username
    type: text
    label: Username
  - name: password
    type: password
    label: Password
  - name: sort
    type: select
    label: Sort
    default: 0
    options:
      0: created
      1: seeders
login:
  path: login.php
  method: post
  inputs:
    username: "{{ .Config.username }}"
    password: "{{ .Config.password }}"
  error:
    - selector: div.error
  test:
    path: index.php
    selector: a[href="logout.php"]
search:
  path: browse.php
  inputs:
    search: "{{ .Keywords }}"
    $raw: "{{ range .Categories }}&c{{.}}=1{{end}}"
  rows:
    selector: table > tbody > tr
    after: 1
  fields:
    title:
      selector: a.name
    title:
      selector: a.name
      filters:
        - name: replace
          args: ["x", "y"]
        - name: trim
    size:
      selector: td:nth-child(5)
      case:
        "img.free": 1
        "*": 0
"#;

    #[test]
    fn definitions_are_read() {
        let def = parse_definition(DEFINITION).unwrap();
        assert_eq!(def.id, "testtracker");
        assert_eq!(def.kind, "private");
        assert_eq!(def.links, ["https://test.example/"]);
        assert_eq!(def.legacy_links, ["https://old.example/"]);
        assert!((def.request_delay - 2.5).abs() < f64::EPSILON);
        assert_eq!(def.caps.category_mappings.len(), 2);
        assert!(def.caps.category_mappings[1].default);
        assert_eq!(def.settings[2].options[1], ("1".into(), "seeders".into()));
        assert_eq!(def.settings[2].default, "0");
        assert_eq!(def.secret_fields(), ["password"]);
        let login = def.login.as_ref().unwrap();
        assert_eq!(login.method, "post");
        assert_eq!(login.inputs.len(), 2);
        assert_eq!(login.test.as_ref().unwrap().path, "index.php");
        assert_eq!(def.search.paths.len(), 1);
        assert_eq!(def.search.paths[0].path, "browse.php");
        assert_eq!(def.search.inputs[1].0, "$raw");
        assert_eq!(def.search.rows.after, 1);
        assert_eq!(def.search.fields.len(), 3);
        assert_eq!(def.search.fields[1].1.filters[0].args, ["x", "y"]);
        assert_eq!(def.search.fields[1].1.filters[1].name, "trim");
        assert_eq!(
            def.search.fields[2].1.case[0],
            ("img.free".into(), "1".into())
        );
        assert!(def.has_games());
    }

    #[test]
    fn defaults_and_errors() {
        let def = parse_definition(
            "id: x\nname: X\nlinks: [https://x.example]\nsearch:\n  paths:\n    - path: s\n",
        )
        .unwrap();
        assert_eq!(def.encoding, "UTF-8");
        assert_eq!(def.settings.len(), 2);
        assert_eq!(def.settings[1].kind, "password");
        assert!(!def.has_games());
        assert!(parse_definition("name: X\nlinks: [a]\n").is_err());
        assert!(parse_definition("id: x\n").is_err());
        assert!(parse_definition("- a\n").is_err());
    }
}
