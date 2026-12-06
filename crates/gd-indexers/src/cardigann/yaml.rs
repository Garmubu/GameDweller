//! Compact YAML reader covering the subset used by Cardigann indexer definitions: block
//! mappings and sequences (indentless sequences included), flow collections, plain, quoted
//! and block scalars, comments.
//!
//! Every scalar is kept as text (`001` stays `001`), mappings keep their key order and allow
//! duplicate keys, which the definitions rely on (`search.fields`). Ported from cinearr.

use std::fmt;

/// A YAML node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Node {
    #[default]
    Null,
    Str(String),
    Seq(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Node {
    /// First value of a mapping key, compared without regard to case (the definitions mix
    /// `requestDelay` and `requestdelay`).
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// The scalar text, if the node is a scalar.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Node::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Scalar value of a key, or an empty string.
    pub fn str_of(&self, key: &str) -> String {
        self.get(key)
            .and_then(Node::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    /// Boolean value of a key (`true`, `yes`, `on`, `y`).
    pub fn bool_of(&self, key: &str) -> bool {
        self.get(key).is_some_and(Node::is_true)
    }

    pub fn is_true(&self) -> bool {
        matches!(
            self.as_str().map(str::to_ascii_lowercase).as_deref(),
            Some("true" | "yes" | "on" | "y")
        )
    }

    /// The node as a list: a scalar where a list is expected becomes a one-element list.
    pub fn as_list(&self) -> Vec<&Node> {
        match self {
            Node::Null => Vec::new(),
            Node::Seq(items) => items.iter().collect(),
            other => vec![other],
        }
    }

    /// Scalars of a list (non-scalar items are skipped).
    pub fn strings(&self) -> Vec<String> {
        self.as_list()
            .into_iter()
            .filter_map(Node::as_str)
            .map(str::to_owned)
            .collect()
    }

    pub fn entries(&self) -> &[(String, Node)] {
        match self {
            Node::Map(entries) => entries,
            _ => &[],
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Node::Null)
    }
}

/// A parse error with its line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError(pub String);

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for YamlError {}

type Result<T> = std::result::Result<T, YamlError>;

/// Parses a YAML document.
pub fn parse(data: &str) -> Result<Node> {
    let text = data
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\t', "    ");
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let trimmed = line.trim();
            if trimmed == "---" || trimmed == "..." || trimmed.starts_with("%YAML") {
                String::new()
            } else {
                line.to_owned()
            }
        })
        .collect();
    let mut parser = Parser { lines, i: 0 };
    parser.skip_blank();
    if parser.i >= parser.lines.len() {
        return Ok(Node::Null);
    }
    let indent = indent_of(&parser.lines[parser.i]);
    let node = parser.parse_node(indent)?;
    parser.skip_blank();
    if parser.i < parser.lines.len() {
        return Err(parser.error(&format!(
            "unexpected content {:?}",
            parser.lines[parser.i].trim()
        )));
    }
    Ok(node)
}

struct Parser {
    lines: Vec<String>,
    i: usize,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_blank(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

fn is_seq_item(t: &str) -> bool {
    t == "-" || t.starts_with("- ")
}

impl Parser {
    fn skip_blank(&mut self) {
        while self.i < self.lines.len() && is_blank(&self.lines[self.i]) {
            self.i += 1;
        }
    }

    fn error(&self, message: &str) -> YamlError {
        YamlError(format!("yaml: line {}: {message}", self.i + 1))
    }

    fn parse_node(&mut self, indent: usize) -> Result<Node> {
        self.skip_blank();
        if self.i >= self.lines.len() {
            return Ok(Node::Null);
        }
        let line = self.lines[self.i].clone();
        let t = line.trim();
        if is_seq_item(t) {
            return self.parse_seq(indent_of(&line));
        }
        if split_key(t).is_some() {
            return self.parse_map(indent_of(&line));
        }
        self.i += 1;
        self.parse_value(t, indent)
    }

    fn parse_seq(&mut self, indent: usize) -> Result<Node> {
        let mut out = Vec::new();
        loop {
            self.skip_blank();
            if self.i >= self.lines.len() {
                break;
            }
            let line = self.lines[self.i].clone();
            if indent_of(&line) != indent || !is_seq_item(line.trim()) {
                break;
            }
            let rest = &line.trim()[1..];
            if rest.trim().is_empty() || rest.trim().starts_with('#') {
                self.i += 1;
                self.skip_blank();
                if self.i < self.lines.len() && indent_of(&self.lines[self.i]) > indent {
                    let child = indent_of(&self.lines[self.i]);
                    out.push(self.parse_node(child)?);
                } else {
                    out.push(Node::Null);
                }
                continue;
            }
            // "- key: value" or "- - x": re-indent the line and parse the nested node at the
            // column of its content.
            let column = indent + 1 + (rest.len() - rest.trim_start_matches(' ').len());
            let content = rest.trim().to_owned();
            if split_key(&content).is_some() || is_seq_item(&content) {
                self.lines[self.i] = format!("{}{content}", " ".repeat(column));
                out.push(self.parse_node(column)?);
                continue;
            }
            self.i += 1;
            out.push(self.parse_value(&content, indent)?);
        }
        Ok(Node::Seq(out))
    }

    fn parse_map(&mut self, indent: usize) -> Result<Node> {
        let mut entries = Vec::new();
        loop {
            self.skip_blank();
            if self.i >= self.lines.len() {
                break;
            }
            let line = self.lines[self.i].clone();
            let line_indent = indent_of(&line);
            if line_indent != indent {
                if line_indent > indent {
                    return Err(self.error("bad indentation"));
                }
                break;
            }
            let t = line.trim();
            if is_seq_item(t) {
                break;
            }
            let Some((key, rest)) = split_key(t) else {
                return Err(self.error(&format!("expected a mapping key, got {t:?}")));
            };
            self.i += 1;
            let rest = strip_comment(&rest).trim().to_owned();
            let value = if rest.is_empty() {
                self.skip_blank();
                if self.i < self.lines.len() {
                    let next = self.lines[self.i].clone();
                    let next_indent = indent_of(&next);
                    if next_indent > indent {
                        self.parse_node(next_indent)?
                    } else if next_indent == indent && is_seq_item(next.trim()) {
                        // indentless sequence
                        self.parse_seq(indent)?
                    } else {
                        Node::Null
                    }
                } else {
                    Node::Null
                }
            } else {
                self.parse_value(&rest, indent)?
            };
            entries.push((key, value));
        }
        Ok(Node::Map(entries))
    }

    /// Parses the value found after `key:` (or `- `). Continuation lines (block scalars,
    /// multi-line flow, quoted or plain scalars) are read from the following lines.
    fn parse_value(&mut self, value: &str, indent: usize) -> Result<Node> {
        let mut v = value.to_owned();
        // tags and anchors are not interpreted
        while v.starts_with('!') || v.starts_with('&') {
            match v.find(' ') {
                Some(space) => v = v[space..].trim().to_owned(),
                None => {
                    v.clear();
                    break;
                }
            }
        }
        if v.is_empty() {
            return Ok(Node::Null);
        }
        match v.as_bytes()[0] {
            b'|' | b'>' => return Ok(Node::Str(self.block_scalar(&v, indent))),
            b'[' | b'{' => {
                let mut full = v.clone();
                while !flow_balanced(&full) && self.i < self.lines.len() {
                    full.push(' ');
                    full.push_str(self.lines[self.i].trim());
                    self.i += 1;
                }
                let mut flow = Flow {
                    s: full.as_bytes(),
                    i: 0,
                };
                return flow.value().map_err(|e| self.error(&e));
            }
            b'"' | b'\'' => {
                let mut full = v.clone();
                while !quote_closed(&full) && self.i < self.lines.len() {
                    let next = self.lines[self.i].trim().to_owned();
                    if next.is_empty() {
                        full.push('\n');
                    } else {
                        full.push(' ');
                        full.push_str(&next);
                    }
                    self.i += 1;
                }
                let mut flow = Flow {
                    s: full.as_bytes(),
                    i: 0,
                };
                return flow.quoted().map(Node::Str).map_err(|e| self.error(&e));
            }
            _ => {}
        }
        // plain scalar, possibly continued on more indented lines
        let mut s = strip_comment(&v).trim().to_owned();
        while self.i < self.lines.len() {
            let next = &self.lines[self.i];
            if is_blank(next) || indent_of(next) <= indent {
                break;
            }
            let nt = next.trim();
            if split_key(nt).is_some() || is_seq_item(nt) {
                break;
            }
            s.push(' ');
            s.push_str(strip_comment(nt).trim());
            self.i += 1;
        }
        if matches!(s.as_str(), "~" | "null" | "Null" | "NULL") {
            return Ok(Node::Null);
        }
        Ok(Node::Str(s))
    }

    fn block_scalar(&mut self, header: &str, indent: usize) -> String {
        let literal = header.starts_with('|');
        let chomp = header[1..].chars().find(|c| *c == '-' || *c == '+');
        let mut raw: Vec<String> = Vec::new();
        let mut block_indent: Option<usize> = None;
        while self.i < self.lines.len() {
            let line = &self.lines[self.i];
            if line.trim().is_empty() {
                raw.push(String::new());
                self.i += 1;
                continue;
            }
            let line_indent = indent_of(line);
            if line_indent <= indent {
                break;
            }
            let block = *block_indent.get_or_insert(line_indent);
            if line_indent < block {
                break;
            }
            raw.push(line[block..].to_owned());
            self.i += 1;
        }
        let mut trailing = 0;
        while raw.last().is_some_and(String::is_empty) {
            raw.pop();
            trailing += 1;
        }
        let mut s = if literal {
            raw.join("\n")
        } else {
            let mut folded = String::new();
            for (index, line) in raw.iter().enumerate() {
                if index > 0 {
                    if line.is_empty() || raw[index - 1].is_empty() || line.starts_with(' ') {
                        folded.push('\n');
                    } else {
                        folded.push(' ');
                    }
                }
                folded.push_str(line);
            }
            folded
        };
        match chomp {
            Some('-') => {}
            Some(_) => {
                s.push('\n');
                s.push_str(&"\n".repeat(trailing));
            }
            None => {
                if !raw.is_empty() {
                    s.push('\n');
                }
            }
        }
        s
    }
}

/// Splits `key: value` (outside quotes and brackets).
fn split_key(t: &str) -> Option<(String, String)> {
    if t.is_empty() || is_seq_item(t) || matches!(t.as_bytes()[0], b'[' | b'{' | b'#') {
        return None;
    }
    let bytes = t.as_bytes();
    if bytes[0] == b'"' || bytes[0] == b'\'' {
        let mut flow = Flow { s: bytes, i: 0 };
        let key = flow.quoted().ok()?;
        let rest = t[flow.i..].trim_start_matches(' ');
        if rest.starts_with(':') && (rest.len() == 1 || rest.as_bytes()[1] == b' ') {
            return Some((key, rest[1..].to_owned()));
        }
        return None;
    }
    for i in 0..bytes.len() {
        if bytes[i] == b'#' && i > 0 && bytes[i - 1] == b' ' {
            return None;
        }
        if bytes[i] == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            return Some((t[..i].trim().to_owned(), t[i + 1..].to_owned()));
        }
    }
    None
}

/// Removes a trailing ` # comment` from a plain value.
fn strip_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let (mut single, mut double) = (false, false);
    for i in 0..bytes.len() {
        match bytes[i] {
            b'\'' if !double => single = !single,
            b'"' if !single && (i == 0 || bytes[i - 1] != b'\\') => double = !double,
            b'#' if !single && !double && (i == 0 || bytes[i - 1] == b' ') => return &s[..i],
            _ => {}
        }
    }
    s
}

fn quote_closed(s: &str) -> bool {
    Flow {
        s: s.as_bytes(),
        i: 0,
    }
    .quoted()
    .is_ok()
}

fn flow_balanced(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let (mut single, mut double) = (false, false);
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if double {
            match c {
                b'\\' => i += 1,
                b'"' => double = false,
                _ => {}
            }
        } else if single {
            if c == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 1;
                } else {
                    single = false;
                }
            }
        } else {
            // a quote opens a quoted scalar only at the start of a value: inside a plain
            // scalar (`desc: Captain's log`) it is an ordinary character
            let at_value_start = bytes[..i]
                .iter()
                .rev()
                .find(|b| **b != b' ')
                .is_none_or(|b| matches!(b, b'[' | b'{' | b',' | b':'));
            match c {
                b'"' if at_value_start => double = true,
                b'\'' if at_value_start => single = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth -= 1,
                b'#' if i > 0 && bytes[i - 1] == b' ' => return depth <= 0,
                _ => {}
            }
        }
        i += 1;
    }
    depth <= 0
}

struct Flow<'a> {
    s: &'a [u8],
    i: usize,
}

impl Flow<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] == b' ' || self.s[self.i] == b'\n') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn text(&self, from: usize, to: usize) -> String {
        String::from_utf8_lossy(&self.s[from..to]).into_owned()
    }

    fn value(&mut self) -> std::result::Result<Node, String> {
        self.ws();
        let Some(first) = self.peek() else {
            return Err("unexpected end of flow collection".into());
        };
        match first {
            b'[' => {
                self.i += 1;
                let mut out = Vec::new();
                loop {
                    self.ws();
                    if self.peek() == Some(b']') {
                        self.i += 1;
                        return Ok(Node::Seq(out));
                    }
                    out.push(self.value()?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Node::Seq(out));
                        }
                        _ => return Err("expected ',' or ']' in a flow sequence".into()),
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut entries = Vec::new();
                loop {
                    self.ws();
                    match self.peek() {
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Node::Map(entries));
                        }
                        None => return Err("unterminated flow mapping".into()),
                        _ => {}
                    }
                    let key = if matches!(self.peek(), Some(b'"' | b'\'')) {
                        self.quoted()?
                    } else {
                        let start = self.i;
                        while let Some(c) = self.peek() {
                            let next = self.s.get(self.i + 1).copied();
                            let is_colon =
                                c == b':' && matches!(next, None | Some(b' ' | b',' | b'}'));
                            if is_colon || c == b',' || c == b'}' {
                                break;
                            }
                            self.i += 1;
                        }
                        self.text(start, self.i).trim().to_owned()
                    };
                    self.ws();
                    let mut value = Node::Null;
                    if self.peek() == Some(b':') {
                        self.i += 1;
                        self.ws();
                        if !matches!(self.peek(), None | Some(b',' | b'}')) {
                            value = self.value()?;
                        }
                    }
                    entries.push((key, value));
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Node::Map(entries));
                        }
                        _ => return Err("expected ',' or '}' in a flow mapping".into()),
                    }
                }
            }
            b'"' | b'\'' => self.quoted().map(Node::Str),
            _ => {
                let start = self.i;
                while let Some(c) = self.peek() {
                    if c == b',' || c == b']' || c == b'}' {
                        break;
                    }
                    if c == b'#' && self.i > 0 && self.s[self.i - 1] == b' ' {
                        break;
                    }
                    self.i += 1;
                }
                let v = self.text(start, self.i).trim().to_owned();
                if v == "~" || v == "null" {
                    Ok(Node::Null)
                } else {
                    Ok(Node::Str(v))
                }
            }
        }
    }

    fn quoted(&mut self) -> std::result::Result<String, String> {
        self.ws();
        let Some(quote) = self.peek() else {
            return Err("expected quoted string".into());
        };
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        while let Some(c) = self.peek() {
            if quote == b'\'' {
                if c == b'\'' {
                    if self.s.get(self.i + 1) == Some(&b'\'') {
                        out.push(b'\'');
                        self.i += 2;
                        continue;
                    }
                    self.i += 1;
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                out.push(c);
                self.i += 1;
                continue;
            }
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                b'\\' => {
                    let Some(&escape) = self.s.get(self.i + 1) else {
                        return Err("bad escape".into());
                    };
                    self.i += 2;
                    match escape {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'0' => out.push(0),
                        b' ' | b'/' | b'\\' | b'"' => out.push(escape),
                        b'x' | b'u' | b'U' => {
                            let n = match escape {
                                b'x' => 2,
                                b'u' => 4,
                                _ => 8,
                            };
                            let Some(hex) = self.s.get(self.i..self.i + n) else {
                                return Err("bad unicode escape".into());
                            };
                            let code = std::str::from_utf8(hex)
                                .ok()
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .and_then(char::from_u32)
                                .ok_or("bad unicode escape")?;
                            let mut buffer = [0u8; 4];
                            out.extend_from_slice(code.encode_utf8(&mut buffer).as_bytes());
                            self.i += n;
                        }
                        b'N' => out.extend_from_slice("\u{85}".as_bytes()),
                        b'_' => out.push(b' '),
                        other => {
                            out.push(b'\\');
                            out.push(other);
                        }
                    }
                }
                _ => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
        Err("unterminated quoted string".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Node {
        Node::Str(v.to_owned())
    }

    #[test]
    fn mappings_sequences_and_scalars() {
        let doc = parse(
            "---\nid: test # comment\nname: \"Test: tracker\"\nnumbers: 001\nlinks:\n  - https://a/\n  - 'https://b/'\nempty:\nflow: [a, \"b, c\", {x: 1}]\nkeys:\n- one\n- two\n",
        )
        .unwrap();
        assert_eq!(doc.get("id"), Some(&s("test")));
        assert_eq!(doc.get("NAME"), Some(&s("Test: tracker")));
        assert_eq!(doc.str_of("numbers"), "001");
        assert_eq!(
            doc.get("links").unwrap().strings(),
            ["https://a/", "https://b/"]
        );
        assert_eq!(doc.get("empty"), Some(&Node::Null));
        assert_eq!(
            doc.get("flow"),
            Some(&Node::Seq(vec![
                s("a"),
                s("b, c"),
                Node::Map(vec![("x".into(), s("1"))])
            ]))
        );
        assert_eq!(doc.get("keys").unwrap().strings(), ["one", "two"]);
        let quotes =
            parse("m:\n  - {id: 1, desc: Captain's log\"}\n  - {id: 2}\nnext: x\n").unwrap();
        assert_eq!(
            quotes.get("m").unwrap().as_list()[0].str_of("desc"),
            "Captain's log\""
        );
        assert_eq!(quotes.str_of("next"), "x");
    }

    #[test]
    fn nested_sequences_of_mappings_and_duplicates() {
        let doc = parse(
            "fields:\n  title:\n    selector: a\n  title:\n    selector: b\n    filters:\n      - name: replace\n        args: [\"x\", \"y\"]\n      - name: trim\n",
        )
        .unwrap();
        let fields = doc.get("fields").unwrap().entries();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[1].1.str_of("selector"), "b");
        let filters = fields[1].1.get("filters").unwrap().as_list();
        assert_eq!(filters.len(), 2);
        assert_eq!(filters[0].get("args").unwrap().strings(), ["x", "y"]);
        assert_eq!(filters[1].str_of("name"), "trim");
    }

    #[test]
    fn block_and_quoted_scalars() {
        let doc = parse(
            "lit: |\n  line one\n  line two\nfold: >-\n  folded\n  text\nq: 'it''s'\nd: \"tab\\tx\\u00e9\"\nmulti: \"first\n  second\"\nplain: one\n  two\n",
        )
        .unwrap();
        assert_eq!(doc.str_of("lit"), "line one\nline two\n");
        assert_eq!(doc.str_of("fold"), "folded text");
        assert_eq!(doc.str_of("q"), "it's");
        assert_eq!(doc.str_of("d"), "tab\txé");
        assert_eq!(doc.str_of("multi"), "first second");
        assert_eq!(doc.str_of("plain"), "one two");
    }

    #[test]
    fn errors_are_reported() {
        assert!(parse("a: 1\n   b: 2\n").is_err());
        assert!(parse("a: [1, 2\n").is_err());
    }
}
