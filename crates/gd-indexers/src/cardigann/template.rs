//! Cardigann templates (`CardigannBase.ApplyGoTemplateText` of Prowlarr).
//!
//! Prowlarr does not run Go's `text/template`: it evaluates a fixed set of constructs with
//! regular expressions, in this order: `re_replace`, `join`, logic functions
//! (`and`, `or`, `eq`, `ne`), `if`/`else`/`end`, `range`, plain variables. Templates are data:
//! they can only read the variables given to them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use fancy_regex::Regex;

/// A template variable: text, list (categories, multi-select settings) or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Var {
    Null,
    Str(String),
    List(Vec<String>),
}

/// Variables keyed like Prowlarr (`.Config.sitelink`, `.Query.Keywords`, `.Result.title`).
#[derive(Debug, Clone, Default)]
pub struct Vars(HashMap<String, Var>);

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: &str, value: Var) {
        self.0.insert(key.to_owned(), value);
    }

    pub fn set_str(&mut self, key: &str, value: impl Into<String>) {
        self.0.insert(key.to_owned(), Var::Str(value.into()));
    }

    pub fn set_null(&mut self, key: &str) {
        self.0.insert(key.to_owned(), Var::Null);
    }

    pub fn get(&self, key: &str) -> Option<&Var> {
        self.0.get(key)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Text value: lists are joined with commas, missing values are empty.
    pub fn str(&self, key: &str) -> String {
        match self.0.get(key) {
            Some(Var::Str(s)) => s.clone(),
            Some(Var::List(list)) => list.join(","),
            _ => String::new(),
        }
    }

    fn as_text(&self, key: &str) -> Option<&str> {
        match self.0.get(key) {
            Some(Var::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn list(&self, key: &str) -> Vec<String> {
        match self.0.get(key) {
            Some(Var::List(list)) => list.clone(),
            Some(Var::Str(s)) if !s.is_empty() => vec![s.clone()],
            _ => Vec::new(),
        }
    }
}

/// Compiles a regular expression once (patterns come from the definitions).
pub fn cached_regex(pattern: &str) -> Result<Arc<Regex>, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Regex>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(regex) = map.get(pattern)
    {
        return Ok(Arc::clone(regex));
    }
    let regex = Arc::new(
        Regex::new(&dotnet_pattern(pattern))
            .map_err(|e| format!("invalid regular expression {pattern:?}: {e}"))?,
    );
    if let Ok(mut map) = cache.lock() {
        if map.len() > 2000 {
            map.clear();
        }
        map.insert(pattern.to_owned(), Arc::clone(&regex));
    }
    Ok(regex)
}

/// .NET Unicode block names used by the definitions, and the script they stand for.
const DOTNET_BLOCKS: &[(&str, &str)] = &[
    ("IsCyrillic", "Cyrillic"),
    ("IsCyrillicSupplement", "Cyrillic"),
    ("IsCJKUnifiedIdeographs", "Han"),
    ("IsHiragana", "Hiragana"),
    ("IsKatakana", "Katakana"),
    ("IsHangulSyllables", "Hangul"),
    ("IsGreek", "Greek"),
    ("IsGreekandCoptic", "Greek"),
    ("IsArabic", "Arabic"),
    ("IsHebrew", "Hebrew"),
    ("IsThai", "Thai"),
];

/// Rewrites the .NET-only parts of a pattern for the `regex` crate: Unicode blocks
/// (`\p{IsCyrillic}`) become the matching scripts and, inside a character class, a bare `[`
/// and a `-` after a shorthand (`[\s-_]`) are literal characters.
pub fn dotnet_pattern(pattern: &str) -> std::borrow::Cow<'_, str> {
    if !pattern.contains('[') && !pattern.contains("{Is") {
        return std::borrow::Cow::Borrowed(pattern);
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut in_class = false;
    // Position (in `chars`) where the current class content starts.
    let mut class_start = 0;
    let mut after_shorthand = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            if (next == 'p' || next == 'P') && chars.get(i + 2) == Some(&'{') {
                let end = chars[i + 3..]
                    .iter()
                    .position(|c| *c == '}')
                    .map_or(chars.len(), |p| i + 3 + p);
                let name: String = chars[i + 3..end.min(chars.len())].iter().collect();
                let script = DOTNET_BLOCKS
                    .iter()
                    .find(|(block, _)| *block == name)
                    .map_or(name.as_str(), |(_, script)| script);
                out.push('\\');
                out.push(next);
                out.push('{');
                out.push_str(script);
                out.push('}');
                i = end + 1;
                after_shorthand = in_class;
                continue;
            }
            out.push(c);
            out.push(next);
            after_shorthand = in_class && matches!(next, 's' | 'S' | 'd' | 'D' | 'w' | 'W');
            i += 2;
            continue;
        }
        if in_class {
            let first = i == class_start;
            match c {
                ']' if !first => in_class = false,
                '[' => {
                    out.push_str("\\[");
                    i += 1;
                    after_shorthand = false;
                    continue;
                }
                '-' if after_shorthand => {
                    out.push_str("\\-");
                    i += 1;
                    after_shorthand = false;
                    continue;
                }
                _ => {}
            }
        } else if c == '[' {
            in_class = true;
            class_start = if chars.get(i + 1) == Some(&'^') {
                i + 2
            } else {
                i + 1
            };
            if class_start == i + 2 {
                out.push_str("[^");
                i += 2;
                after_shorthand = false;
                continue;
            }
        }
        out.push(c);
        after_shorthand = false;
        i += 1;
    }
    std::borrow::Cow::Owned(out)
}

/// A .NET replacement string for the `regex` crate: `$1a` means group 1 followed by `a`.
pub fn dotnet_replacement(replacement: &str) -> String {
    let b = replacement.as_bytes();
    let mut out = String::with_capacity(replacement.len() + 4);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' && i + 1 < b.len() {
            if b[i + 1] == b'$' {
                out.push_str("$$");
                i += 2;
                continue;
            }
            let digits = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 {
                out.push_str("${");
                out.push_str(&replacement[i + 1..i + 1 + digits]);
                out.push('}');
                i += 1 + digits;
                continue;
            }
        }
        let c = replacement[i..].chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Replaces every match of `pattern` (a .NET-style pattern) in `text`.
pub fn regex_replace_all(pattern: &str, text: &str, replacement: &str) -> Result<String, String> {
    let regex = cached_regex(pattern)?;
    Ok(regex
        .replace_all(text, dotnet_replacement(replacement).as_str())
        .into_owned())
}

struct Patterns {
    re_replace: Regex,
    join: Regex,
    if_else: Regex,
    range: Regex,
    variable: Regex,
}

fn patterns() -> Result<&'static Patterns, String> {
    static PATTERNS: OnceLock<Result<Patterns, String>> = OnceLock::new();
    PATTERNS
        .get_or_init(|| {
            let compile = |p: &str| Regex::new(p).map_err(|e| e.to_string());
            Ok(Patterns {
                re_replace: compile(
                    r#"\{\{\s*re_replace\s+(\..+?)\s+"(.*?)"\s+"(.*?)"\s*\}\}"#,
                )?,
                join: compile(r#"\{\{\s*join\s+(\..+?)\s+"(.*?)"\s*\}\}"#)?,
                if_else: compile(
                    r"\{\{\s*if\s*(.+?)\s*\}\}(.*?)\{\{\s*else\s*\}\}(.*?)\{\{\s*end\s*\}\}",
                )?,
                range: compile(
                    r"\{\{\s*range\s*(((?P<index>\$.+?),)((\s*(?P<element>.+?)\s*(:=)\s*)))?(?P<variable>.+?)\s*\}\}(?P<prefix>.*?)\{\{\.\}\}(?P<postfix>.*?)\{\{end\}\}",
                )?,
                variable: compile(r"\{\{\s*(\..+?)\s*\}\}")?,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Collected matches of a pattern: whole text and groups.
fn find_all(regex: &Regex, text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut out = Vec::new();
    for captures in regex.captures_iter(text) {
        let captures = captures.map_err(|e| e.to_string())?;
        out.push(
            (0..captures.len())
                .map(|i| {
                    captures
                        .get(i)
                        .map(|m| m.as_str().to_owned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    Ok(out)
}

fn find_all_named(
    regex: &Regex,
    text: &str,
    names: &[&str],
) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut out = Vec::new();
    for captures in regex.captures_iter(text) {
        let captures = captures.map_err(|e| e.to_string())?;
        let whole = captures
            .get(0)
            .map(|m| m.as_str().to_owned())
            .unwrap_or_default();
        let values = names
            .iter()
            .map(|name| {
                captures
                    .name(name)
                    .map(|m| m.as_str().to_owned())
                    .unwrap_or_default()
            })
            .collect();
        out.push((whole, values));
    }
    Ok(out)
}

/// A logic call found in the template: byte span, function, parameters with their offsets.
struct Logic {
    start: usize,
    end: usize,
    function: &'static str,
    params: Vec<(usize, String)>,
}

/// Finds the first `and|or|eq|ne` call followed by at least two parameters
/// (`\b(and|or|eq|ne)(?:\s+(\(?\.[^\)\s]+\)?|"[^"]+")){2,}`).
fn find_logic(template: &str) -> Option<Logic> {
    let b = template.as_bytes();
    for start in 0..b.len() {
        if start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_') {
            continue;
        }
        let Some(function) = ["and", "or", "eq", "ne"]
            .into_iter()
            .find(|f| template[start..].starts_with(f))
        else {
            continue;
        };
        let mut i = start + function.len();
        let mut params = Vec::new();
        let mut end = i;
        loop {
            let spaces = b[i..]
                .iter()
                .take_while(|c| c.is_ascii_whitespace())
                .count();
            if spaces == 0 {
                break;
            }
            let p = i + spaces;
            let param_end = if b.get(p) == Some(&b'"') {
                match template[p + 1..].find('"') {
                    Some(close) if close > 0 => Some(p + 1 + close + 1),
                    _ => None,
                }
            } else {
                let mut q = p;
                if b.get(q) == Some(&b'(') {
                    q += 1;
                }
                if b.get(q) == Some(&b'.') {
                    let body = b[q + 1..]
                        .iter()
                        .take_while(|c| **c != b')' && !c.is_ascii_whitespace())
                        .count();
                    if body > 0 {
                        let mut e = q + 1 + body;
                        if b.get(e) == Some(&b')') {
                            e += 1;
                        }
                        Some(e)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            let Some(param_end) = param_end else {
                break;
            };
            params.push((p, template[p..param_end].to_owned()));
            i = param_end;
            end = param_end;
        }
        if params.len() >= 2 {
            return Some(Logic {
                start,
                end,
                function,
                params,
            });
        }
    }
    None
}

/// Expands a Cardigann template. `modifier` transforms expanded values (URL encoding of
/// paths).
pub fn apply_template(
    template: &str,
    vars: &Vars,
    modifier: Option<&dyn Fn(&str) -> String>,
) -> Result<String, String> {
    if template.trim().is_empty() || !template.contains("{{") {
        return Ok(template.to_owned());
    }
    let modify = |s: &str| -> String {
        match modifier {
            Some(f) => f(s),
            None => s.to_owned(),
        }
    };
    let patterns = patterns()?;
    let mut template = template.to_owned();

    for groups in find_all(&patterns.re_replace, &template)? {
        let input = vars.str(&groups[1]);
        let replaced = regex_replace_all(&groups[2], &input, &groups[3])?;
        template = template.replace(&groups[0], &modify(&replaced));
    }

    for groups in find_all(&patterns.join, &template)? {
        let joined = vars.list(&groups[1]).join(&groups[2]);
        template = template.replace(&groups[0], &modify(&joined));
    }

    for _ in 0..1000 {
        let Some(logic) = find_logic(&template) else {
            break;
        };
        let mut end = logic.end;
        let params: Vec<String> = logic
            .params
            .iter()
            .map(|(_, p)| p.trim_matches(['(', ')']).to_owned())
            .collect();
        let result = match logic.function {
            "and" | "or" => {
                let is_and = logic.function == "and";
                let mut result = String::new();
                for p in params.iter().filter(|p| !p.starts_with('"')) {
                    result = p.clone();
                    let value = vars.as_text(p).unwrap_or_default();
                    if value.trim().is_empty() == is_and {
                        break;
                    }
                }
                result
            }
            _ => {
                if logic.params.len() > 2 {
                    end = logic.params[2].0;
                }
                let value = |p: &str| -> Option<String> {
                    if p.starts_with('"') {
                        Some(p.trim_matches('"').to_owned())
                    } else {
                        vars.as_text(p).map(str::to_owned)
                    }
                };
                let equal = value(&params[0]) == value(&params[1]);
                if equal == (logic.function == "eq") {
                    ".True".to_owned()
                } else {
                    ".False".to_owned()
                }
            }
        };
        template = format!("{}{}{}", &template[..logic.start], result, &template[end..]);
    }

    for groups in find_all(&patterns.if_else, &template)? {
        let condition = &groups[1];
        if !condition.starts_with('.') {
            return Err(format!("template condition {condition:?} not supported"));
        }
        let state = match vars.get(condition) {
            Some(Var::Str(s)) => !s.trim().is_empty(),
            Some(Var::List(list)) => !list.is_empty(),
            _ => false,
        };
        let replacement = if state { &groups[2] } else { &groups[3] };
        template = template.replace(&groups[0], replacement);
    }

    for (whole, values) in find_all_named(
        &patterns.range,
        &template,
        &["index", "variable", "prefix", "postfix"],
    )? {
        let (index, variable, prefix, postfix) = (&values[0], &values[1], &values[2], &values[3]);
        let index_marker = format!("{{{{{index}}}}}");
        let mut expanded = String::new();
        for (i, value) in vars.list(variable).iter().enumerate() {
            let value = modify(value);
            if index.trim().is_empty() {
                expanded.push_str(prefix);
                expanded.push_str(&value);
                expanded.push_str(postfix);
            } else {
                let position = i.to_string();
                expanded.push_str(&prefix.replace(&index_marker, &position));
                expanded.push_str(&value);
                expanded.push_str(&postfix.replace(&index_marker, &position));
            }
        }
        template = template.replace(&whole, &expanded);
    }

    for groups in find_all(&patterns.variable, &template)? {
        let value = match vars.get(&groups[1]) {
            None | Some(Var::Null) => String::new(),
            Some(_) => vars.str(&groups[1]),
        };
        template = template.replace(&groups[0], &modify(&value));
    }
    Ok(template)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from Prowlarr ApplyGoTemplateTextFixture.
    #[test]
    fn prowlarr_template_cases() {
        let mut vars = Vars::new();
        vars.set_str(".Config.sitelink", "https://somesite.com/");
        vars.set_str(".True", "True");
        vars.set_null(".False");
        vars.set_str(".Today.Year", "2024");
        vars.set(".Categories", Var::List(vec!["tv".into(), "movies".into()]));
        vars.set_str(".Query.Keywords", "abc def");
        vars.set_str(".Config.sort", "seeders");
        let cases = [
            (
                "{{ range .Categories}}&categories[]={{.}}{{end}}",
                "&categories[]=tv&categories[]=movies",
            ),
            (
                "{{ range $i, $e := .Categories}}&categories[{{$i}}]={{.}}{{end}}",
                "&categories[0]=tv&categories[1]=movies",
            ),
            (
                "{{ range $index, $element := .Categories}}&categories[{{$index}}]={{.}}+postIndex[{{$index}}]{{end}}",
                "&categories[0]=tv+postIndex[0]&categories[1]=movies+postIndex[1]",
            ),
            (
                r#"{{ re_replace .Query.Keywords "[^a-zA-Z0-9]+" "%" }}"#,
                "abc%def",
            ),
            (r#"{{ join .Categories ", " }}"#, "tv, movies"),
            ("{{ .Today.Year }}", "2024"),
            ("{{if .False }}0{{else}}1{{end}}", "1"),
            ("{{if .True }}0{{else}}1{{end}}", "0"),
            (
                r#"{{ if eq .Config.sort "seeders" }}S{{ else }}T{{ end }}"#,
                "S",
            ),
            (
                r#"{{ if ne .Config.sort "seeders" }}S{{ else }}T{{ end }}"#,
                "T",
            ),
            (
                "{{ if or .False .Query.Keywords }}Y{{ else }}N{{ end }}",
                "Y",
            ),
            ("{{ if and .True .False }}Y{{ else }}N{{ end }}", "N"),
            (
                "{{ if and .True .Query.Keywords }}Y{{ else }}N{{ end }}",
                "Y",
            ),
            (
                "{{ .Config.sitelink }}x{{ .Missing }}",
                "https://somesite.com/x",
            ),
            ("no template", "no template"),
        ];
        for (template, expected) in cases {
            assert_eq!(
                apply_template(template, &vars, None).unwrap(),
                expected,
                "{template}"
            );
        }
    }

    #[test]
    fn modifiers_and_replacements() {
        let mut vars = Vars::new();
        vars.set_str(".Keywords", "a b&c");
        let encode = |s: &str| s.replace(' ', "+").replace('&', "%26");
        assert_eq!(
            apply_template("search/{{ .Keywords }}/", &vars, Some(&encode)).unwrap(),
            "search/a+b%26c/"
        );
        assert_eq!(dotnet_replacement("$1a$$${name}"), "${1}a$$${name}");
        assert_eq!(
            regex_replace_all(r"(\d+)x", "12x 3x", "$1a").unwrap(),
            "12a 3a"
        );
        assert_eq!(
            regex_replace_all(r"(?<=a)b", "ab cb", "X").unwrap(),
            "aX cb"
        );
        assert!(apply_template("{{ if somefunc }}a{{ else }}b{{ end }}", &vars, None).is_err());
    }

    #[test]
    fn dotnet_unicode_blocks_become_scripts() {
        assert_eq!(
            dotnet_pattern(r"([\p{IsCJKUnifiedIdeographs}\W]+)"),
            r"([\p{Han}\W]+)"
        );
        assert_eq!(dotnet_pattern(r"\P{IsCyrillic}"), r"\P{Cyrillic}");
        assert_eq!(dotnet_pattern(r"T[\s-_]?(\d)"), r"T[\s\-_]?(\d)");
        assert_eq!(dotnet_pattern(r"[@[\]^_]"), r"[@\[\]^_]");
        assert_eq!(dotnet_pattern(r"[^]a[]"), r"[^]a\[]");
        assert_eq!(dotnet_pattern(r"(a|b)[0-9]"), r"(a|b)[0-9]");
        assert_eq!(
            regex_replace_all(r"[\p{IsCyrillic}]+", "Игра Portal", "").as_deref(),
            Ok(" Portal")
        );
    }
}
