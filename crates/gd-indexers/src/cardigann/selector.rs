//! CSS selector engine over [`Dom`], covering what Cardigann definitions use: combinators,
//! attribute operators, structural pseudo-classes, `:not`, `:is`, `:has` (relative
//! selectors), `:contains`, `:containsOwn` and the jQuery-style `:eq`, `:lt` and `:gt`.
//! Ported from cinearr.

use super::dom::{Dom, Kind, NodeId};

/// A compiled selector list.
#[derive(Debug, Clone)]
pub struct Selector {
    groups: Vec<Complex>,
}

#[derive(Debug, Clone)]
struct Complex {
    /// Leading combinator of a relative selector (`:has(> a)`).
    lead: u8,
    parts: Vec<Compound>,
    /// `combs[i]` links `parts[i]` and `parts[i + 1]`.
    combs: Vec<u8>,
}

#[derive(Debug, Clone)]
struct Compound {
    tag: String,
    conds: Vec<Cond>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrOp {
    Exists,
    Equals,
    NotEquals,
    Word,
    Dash,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nth {
    Child,
    LastChild,
    OfType,
    LastOfType,
}

#[derive(Debug, Clone)]
enum Cond {
    Id(String),
    Class(String),
    Attr {
        name: String,
        op: AttrOp,
        value: String,
        fold: bool,
    },
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    Empty,
    Root,
    Checked,
    Selected,
    Disabled,
    Enabled,
    Link,
    /// The element the query starts from.
    Scope,
    Not(Selector),
    Is(Selector),
    Has(Vec<Complex>),
    Contains(String),
    ContainsOwn(String),
    Nth {
        kind: Nth,
        a: i64,
        b: i64,
    },
    Eq(i64),
    Lt(i64),
    Gt(i64),
}

impl Selector {
    /// Parses a selector list.
    pub fn compile(source: &str) -> Result<Selector, String> {
        let mut parser = SelParser {
            s: source.as_bytes(),
            i: 0,
        };
        let groups = parser
            .list(false)
            .map_err(|e| format!("css: {e} in {source:?}"))?;
        parser.ws();
        if parser.i < parser.s.len() {
            return Err(format!(
                "css: unexpected {:?} in {source:?}",
                String::from_utf8_lossy(&parser.s[parser.i..])
            ));
        }
        Ok(Selector { groups })
    }

    /// Whether `id` matches (`:scope` is the root of the document).
    pub fn matches(&self, dom: &Dom, id: NodeId) -> bool {
        self.matches_in(dom, id, None)
    }

    fn matches_in(&self, dom: &Dom, id: NodeId, scope: Option<NodeId>) -> bool {
        if !dom.is_element(id) {
            return false;
        }
        self.groups
            .iter()
            .any(|group| match_complex(dom, id, group, group.parts.len() - 1, None, scope))
    }

    /// Matching descendants of `root`, in document order (`:scope` is `root`).
    pub fn query_all(&self, dom: &Dom, root: NodeId) -> Vec<NodeId> {
        dom.descendants(root)
            .into_iter()
            .filter(|&id| self.matches_in(dom, id, Some(root)))
            .collect()
    }

    /// First matching descendant of `root` (`:scope` is `root`).
    pub fn query(&self, dom: &Dom, root: NodeId) -> Option<NodeId> {
        dom.descendants(root)
            .into_iter()
            .find(|&id| self.matches_in(dom, id, Some(root)))
    }
}

/// Compiles `selector` and returns the first match under `root`.
pub fn query_selector(dom: &Dom, root: NodeId, selector: &str) -> Result<Option<NodeId>, String> {
    Ok(Selector::compile(selector)?.query(dom, root))
}

/// Compiles `selector` and returns every match under `root`.
pub fn query_selector_all(dom: &Dom, root: NodeId, selector: &str) -> Result<Vec<NodeId>, String> {
    Ok(Selector::compile(selector)?.query_all(dom, root))
}

/// Compiles `selector` and tests `id`.
pub fn matches(dom: &Dom, id: NodeId, selector: &str) -> Result<bool, String> {
    Ok(Selector::compile(selector)?.matches(dom, id))
}

fn match_compound(dom: &Dom, id: NodeId, compound: &Compound, scope: Option<NodeId>) -> bool {
    if !dom.is_element(id) {
        return false;
    }
    if !compound.tag.is_empty() && compound.tag != "*" && compound.tag != dom.tag(id) {
        return false;
    }
    compound
        .conds
        .iter()
        .all(|cond| match_cond(dom, id, cond, scope))
}

/// Matches `parts[0..=index]` ending at `id`. `anchor` is the subject of a relative
/// selector (`:has`): the left-most part must relate to it through `group.lead`.
fn match_complex(
    dom: &Dom,
    id: NodeId,
    group: &Complex,
    index: usize,
    anchor: Option<NodeId>,
    scope: Option<NodeId>,
) -> bool {
    if !match_compound(dom, id, &group.parts[index], scope) {
        return false;
    }
    if index == 0 {
        return match anchor {
            None => true,
            Some(anchor) => related(dom, anchor, id, group.lead),
        };
    }
    match group.combs[index - 1] {
        b'>' => dom
            .parent_element(id)
            .is_some_and(|p| match_complex(dom, p, group, index - 1, anchor, scope)),
        b'+' => dom
            .previous_element_sibling(id)
            .is_some_and(|p| match_complex(dom, p, group, index - 1, anchor, scope)),
        b'~' => {
            let mut previous = dom.previous_element_sibling(id);
            while let Some(p) = previous {
                if match_complex(dom, p, group, index - 1, anchor, scope) {
                    return true;
                }
                previous = dom.previous_element_sibling(p);
            }
            false
        }
        _ => {
            let mut parent = dom.parent_element(id);
            while let Some(p) = parent {
                if match_complex(dom, p, group, index - 1, anchor, scope) {
                    return true;
                }
                parent = dom.parent_element(p);
            }
            false
        }
    }
}

/// Relation between the `:has` subject and a matched node.
fn related(dom: &Dom, anchor: NodeId, x: NodeId, lead: u8) -> bool {
    match lead {
        b'>' => dom.parent(x) == Some(anchor),
        b'+' => dom.previous_element_sibling(x) == Some(anchor),
        b'~' => {
            let mut previous = dom.previous_element_sibling(x);
            while let Some(p) = previous {
                if p == anchor {
                    return true;
                }
                previous = dom.previous_element_sibling(p);
            }
            false
        }
        _ => {
            let mut parent = dom.parent(x);
            while let Some(p) = parent {
                if p == anchor {
                    return true;
                }
                parent = dom.parent(p);
            }
            false
        }
    }
}

fn has_word(list: &str, word: &str) -> bool {
    list.split_ascii_whitespace().any(|w| w == word)
}

fn child_index(dom: &Dom, id: NodeId, from_end: bool) -> i64 {
    let Some(parent) = dom.parent(id) else {
        return 1;
    };
    let elements = dom.element_children(parent);
    match elements.iter().position(|&c| c == id) {
        Some(position) if from_end => (elements.len() - position) as i64,
        Some(position) => position as i64 + 1,
        None => 0,
    }
}

fn type_index(dom: &Dom, id: NodeId) -> (i64, i64) {
    let Some(parent) = dom.parent(id) else {
        return (1, 1);
    };
    let tag = dom.tag(id);
    let (mut index, mut total) = (0, 0);
    for &child in dom.children(parent) {
        if dom.is_element(child) && dom.tag(child) == tag {
            total += 1;
            if child == id {
                index = total;
            }
        }
    }
    (index, total)
}

fn nth_match(a: i64, b: i64, position: i64) -> bool {
    if a == 0 {
        return position == b;
    }
    let d = position - b;
    d % a == 0 && d / a >= 0
}

fn match_cond(dom: &Dom, id: NodeId, cond: &Cond, scope: Option<NodeId>) -> bool {
    match cond {
        Cond::Id(value) => dom.attr(id, "id") == Some(value.as_str()),
        Cond::Class(class) => has_word(dom.attr(id, "class").unwrap_or_default(), class),
        Cond::Attr {
            name,
            op,
            value,
            fold,
        } => {
            let Some(actual) = dom.attr(id, name) else {
                return *op == AttrOp::NotEquals;
            };
            let actual = if *fold {
                actual.to_lowercase()
            } else {
                actual.to_owned()
            };
            match op {
                AttrOp::Exists => true,
                AttrOp::Equals => actual == *value,
                AttrOp::NotEquals => actual != *value,
                AttrOp::Word => has_word(&actual, value),
                AttrOp::Dash => actual == *value || actual.starts_with(&format!("{value}-")),
                AttrOp::Prefix => !value.is_empty() && actual.starts_with(value.as_str()),
                AttrOp::Suffix => !value.is_empty() && actual.ends_with(value.as_str()),
                AttrOp::Substring => !value.is_empty() && actual.contains(value.as_str()),
            }
        }
        Cond::FirstChild => dom.parent(id).is_some() && dom.previous_element_sibling(id).is_none(),
        Cond::LastChild => dom.parent(id).is_some() && dom.next_element_sibling(id).is_none(),
        Cond::OnlyChild => {
            dom.previous_element_sibling(id).is_none() && dom.next_element_sibling(id).is_none()
        }
        Cond::FirstOfType => type_index(dom, id).0 == 1,
        Cond::LastOfType => {
            let (index, total) = type_index(dom, id);
            index == total
        }
        Cond::OnlyOfType => type_index(dom, id).1 == 1,
        Cond::Empty => dom.children(id).iter().all(|&c| match dom.kind(c) {
            Kind::Element => false,
            Kind::Text => dom.own_text(c).is_empty(),
            _ => true,
        }),
        Cond::Root => dom
            .parent(id)
            .is_some_and(|p| dom.kind(p) == Kind::Document),
        Cond::Checked => {
            dom.attr(id, "checked").is_some()
                || (dom.tag(id) == "option" && dom.attr(id, "selected").is_some())
        }
        Cond::Selected => dom.attr(id, "selected").is_some(),
        Cond::Disabled => dom.attr(id, "disabled").is_some(),
        Cond::Enabled => dom.attr(id, "disabled").is_none(),
        Cond::Link => dom.tag(id) == "a" && dom.attr(id, "href").is_some(),
        Cond::Not(selector) => !selector.matches_in(dom, id, scope),
        Cond::Is(selector) => selector.matches_in(dom, id, scope),
        Cond::Scope => scope.map_or_else(|| match_cond(dom, id, &Cond::Root, None), |s| s == id),
        Cond::Has(groups) => groups.iter().any(|group| {
            let candidates: Vec<NodeId> = match group.lead {
                b'+' | b'~' => {
                    let mut out = Vec::new();
                    let mut next = dom.next_element_sibling(id);
                    while let Some(sibling) = next {
                        out.push(sibling);
                        out.extend(dom.descendants(sibling));
                        next = dom.next_element_sibling(sibling);
                    }
                    out
                }
                _ => dom.descendants(id),
            };
            candidates
                .into_iter()
                .any(|c| match_complex(dom, c, group, group.parts.len() - 1, Some(id), scope))
        }),
        Cond::Contains(text) => dom.text_content(id).contains(text.as_str()),
        Cond::ContainsOwn(text) => dom.own_text_content(id).contains(text.as_str()),
        Cond::Nth { kind, a, b } => {
            let position = match kind {
                Nth::Child => child_index(dom, id, false),
                Nth::LastChild => child_index(dom, id, true),
                Nth::OfType => type_index(dom, id).0,
                Nth::LastOfType => {
                    let (index, total) = type_index(dom, id);
                    total - index + 1
                }
            };
            nth_match(*a, *b, position)
        }
        Cond::Eq(k) => child_index(dom, id, false) - 1 == *k,
        Cond::Lt(k) => child_index(dom, id, false) - 1 < *k,
        Cond::Gt(k) => child_index(dom, id, false) - 1 > *k,
    }
}

struct SelParser<'a> {
    s: &'a [u8],
    i: usize,
}

fn is_ident_char(c: u8) -> bool {
    c == b'-' || c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    let b = t.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
        return t[1..t.len() - 1].to_owned();
    }
    t.to_owned()
}

impl SelParser<'_> {
    fn ws(&mut self) -> bool {
        let start = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
        self.i > start
    }

    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }

    fn list(&mut self, relative: bool) -> Result<Vec<Complex>, String> {
        let mut out = Vec::new();
        loop {
            self.ws();
            out.push(self.complex(relative)?);
            self.ws();
            if self.peek() == b',' {
                self.i += 1;
                continue;
            }
            return Ok(out);
        }
    }

    fn complex(&mut self, relative: bool) -> Result<Complex, String> {
        let mut group = Complex {
            lead: b' ',
            parts: Vec::new(),
            combs: Vec::new(),
        };
        if relative {
            self.ws();
            let c = self.peek();
            if matches!(c, b'>' | b'+' | b'~') {
                group.lead = c;
                self.i += 1;
                self.ws();
            }
        }
        loop {
            group.parts.push(self.compound()?);
            let had_ws = self.ws();
            let c = self.peek();
            if matches!(c, b'>' | b'+' | b'~') {
                self.i += 1;
                self.ws();
                group.combs.push(c);
            } else if matches!(c, 0 | b',' | b')') {
                return Ok(group);
            } else if had_ws {
                group.combs.push(b' ');
            } else {
                return Err(format!("unexpected {:?}", c as char));
            }
        }
    }

    /// Takes the character following a backslash as it is, if one starts here.
    fn escaped(&mut self, out: &mut Vec<u8>) -> bool {
        let escape = self.s[self.i] == b'\\' && self.i + 1 < self.s.len();
        if escape {
            out.push(self.s[self.i + 1]);
            self.i += 2;
        }
        escape
    }

    fn ident(&mut self) -> String {
        let mut out = Vec::new();
        while self.i < self.s.len() {
            if self.escaped(&mut out) {
                continue;
            }
            let c = self.s[self.i];
            if !is_ident_char(c) {
                break;
            }
            out.push(c);
            self.i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = self.s[self.i];
        self.i += 1;
        let mut out = Vec::new();
        while self.i < self.s.len() {
            if self.escaped(&mut out) {
                continue;
            }
            let c = self.s[self.i];
            if c == quote {
                self.i += 1;
                return Ok(String::from_utf8_lossy(&out).into_owned());
            }
            out.push(c);
            self.i += 1;
        }
        Err("unterminated string".into())
    }

    fn compound(&mut self) -> Result<Compound, String> {
        let mut compound = Compound {
            tag: String::new(),
            conds: Vec::new(),
        };
        if self.peek() == b'*' {
            compound.tag = "*".into();
            self.i += 1;
        } else if is_ident_char(self.peek()) && !self.peek().is_ascii_digit() {
            compound.tag = self.ident().to_ascii_lowercase();
        }
        while self.i < self.s.len() {
            match self.peek() {
                b'#' => {
                    self.i += 1;
                    compound.conds.push(Cond::Id(self.ident()));
                }
                b'.' => {
                    self.i += 1;
                    compound.conds.push(Cond::Class(self.ident()));
                }
                b'[' => compound.conds.push(self.attribute()?),
                b':' => {
                    self.i += 1;
                    if self.peek() == b':' {
                        // pseudo-element: ignored
                        self.i += 1;
                        self.ident();
                        continue;
                    }
                    compound.conds.push(self.pseudo()?);
                }
                _ => {
                    if compound.tag.is_empty() && compound.conds.is_empty() {
                        return Err(format!("expected a selector at {}", self.i));
                    }
                    return Ok(compound);
                }
            }
        }
        if compound.tag.is_empty() && compound.conds.is_empty() {
            return Err("empty selector".into());
        }
        Ok(compound)
    }

    fn attribute(&mut self) -> Result<Cond, String> {
        self.i += 1; // [
        self.ws();
        let name = self.ident().to_ascii_lowercase();
        self.ws();
        if self.peek() == b']' {
            self.i += 1;
            return Ok(Cond::Attr {
                name,
                op: AttrOp::Exists,
                value: String::new(),
                fold: false,
            });
        }
        let mut op = String::new();
        while self.i < self.s.len() && b"~|^$*!=".contains(&self.s[self.i]) {
            op.push(self.s[self.i] as char);
            self.i += 1;
        }
        self.ws();
        let value = if matches!(self.peek(), b'"' | b'\'') {
            self.string()?
        } else {
            let start = self.i;
            while self.i < self.s.len() && self.s[self.i] != b']' && self.s[self.i] != b' ' {
                self.i += 1;
            }
            String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
        };
        self.ws();
        let mut fold = false;
        match self.peek() {
            b'i' | b'I' => {
                fold = true;
                self.i += 1;
                self.ws();
            }
            b's' | b'S' => {
                self.i += 1;
                self.ws();
            }
            _ => {}
        }
        if self.peek() != b']' {
            return Err("expected ']'".into());
        }
        self.i += 1;
        let op = match op.as_str() {
            "=" => AttrOp::Equals,
            "!=" => AttrOp::NotEquals,
            "~=" => AttrOp::Word,
            "|=" => AttrOp::Dash,
            "^=" => AttrOp::Prefix,
            "$=" => AttrOp::Suffix,
            "*=" => AttrOp::Substring,
            other => return Err(format!("unknown attribute operator {other:?}")),
        };
        Ok(Cond::Attr {
            name,
            op,
            value: if fold { value.to_lowercase() } else { value },
            fold,
        })
    }

    /// Raw text between balanced parentheses.
    fn argument(&mut self) -> Result<String, String> {
        if self.peek() != b'(' {
            return Err("expected '('".into());
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 1;
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'"' | b'\'' => {
                    self.string()?;
                    continue;
                }
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        let argument = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
                        self.i += 1;
                        return Ok(argument);
                    }
                }
                _ => {}
            }
            self.i += 1;
        }
        Err("unbalanced parentheses".into())
    }

    fn pseudo(&mut self) -> Result<Cond, String> {
        let name = self.ident().to_ascii_lowercase();
        let simple = match name.as_str() {
            "first-child" => Some(Cond::FirstChild),
            "last-child" => Some(Cond::LastChild),
            "only-child" => Some(Cond::OnlyChild),
            "first-of-type" => Some(Cond::FirstOfType),
            "last-of-type" => Some(Cond::LastOfType),
            "only-of-type" => Some(Cond::OnlyOfType),
            "empty" => Some(Cond::Empty),
            "root" => Some(Cond::Root),
            "checked" => Some(Cond::Checked),
            "selected" => Some(Cond::Selected),
            "disabled" => Some(Cond::Disabled),
            "enabled" => Some(Cond::Enabled),
            "link" | "any-link" => Some(Cond::Link),
            "scope" => Some(Cond::Scope),
            _ => None,
        };
        if let Some(cond) = simple {
            return Ok(cond);
        }
        let argument = self.argument().map_err(|e| format!(":{name} {e}"))?;
        match name.as_str() {
            "not" | "is" | "matches" | "where" => {
                let mut sub = SelParser {
                    s: argument.as_bytes(),
                    i: 0,
                };
                let groups = sub.list(false)?;
                let selector = Selector { groups };
                Ok(if name == "not" {
                    Cond::Not(selector)
                } else {
                    Cond::Is(selector)
                })
            }
            "has" => {
                let mut sub = SelParser {
                    s: argument.as_bytes(),
                    i: 0,
                };
                Ok(Cond::Has(sub.list(true)?))
            }
            "contains" | "-soup-contains" => Ok(Cond::Contains(unquote(&argument))),
            "containsown" | "-soup-contains-own" => Ok(Cond::ContainsOwn(unquote(&argument))),
            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                let (a, b) = parse_nth(&argument)?;
                let kind = match name.as_str() {
                    "nth-child" => Nth::Child,
                    "nth-last-child" => Nth::LastChild,
                    "nth-of-type" => Nth::OfType,
                    _ => Nth::LastOfType,
                };
                Ok(Cond::Nth { kind, a, b })
            }
            "eq" | "lt" | "gt" => {
                let k: i64 = argument
                    .trim()
                    .parse()
                    .map_err(|_| format!(":{name} needs a number"))?;
                Ok(match name.as_str() {
                    "eq" => Cond::Eq(k),
                    "lt" => Cond::Lt(k),
                    _ => Cond::Gt(k),
                })
            }
            _ => Err(format!("unsupported pseudo-class :{name}")),
        }
    }
}

fn parse_nth(argument: &str) -> Result<(i64, i64), String> {
    let mut s: String = argument
        .trim()
        .chars()
        .filter(|c| *c != ' ')
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some(position) = s.find("of")
        && position > 0
    {
        s.truncate(position);
    }
    match s.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    let bad = || format!("invalid nth expression {argument:?}");
    let Some((a, b)) = s.split_once('n') else {
        return s.parse().map(|b| (0, b)).map_err(|_| bad());
    };
    let a = match a {
        "" | "+" => 1,
        "-" => -1,
        other => other.parse().map_err(|_| bad())?,
    };
    let b = if b.is_empty() {
        0
    } else {
        b.parse().map_err(|_| bad())?
    };
    Ok((a, b))
}

#[cfg(test)]
mod tests {
    use super::super::dom::DOCUMENT;
    use super::*;

    const PAGE: &str = r#"<html><body>
<table class="list torrents" id="t">
<tr><th>Cat</th><th>Name</th></tr>
<tr class="row"><td class="cat"><a href="/browse?cat=42">HD</a></td><td class="name"><a href="/c">x</a><a href="/t/1" title="One">Game.One-GRP</a></td><td>FREE</td></tr>
<tr class="row"><td class="cat"><a href="/browse?cat=7">TV</a></td><td class="name"><a href="/t/2">Game.Two</a></td><td><img src="/pic/freeleech.png"></td></tr>
</table><div lang="en-US"><p>first</p><p>second <b>bold</b></p><span></span></div></body></html>"#;

    fn texts(dom: &Dom, ids: &[NodeId]) -> Vec<String> {
        ids.iter().map(|&id| dom.text_content(id)).collect()
    }

    fn all(dom: &Dom, selector: &str) -> Vec<String> {
        texts(dom, &query_selector_all(dom, DOCUMENT, selector).unwrap())
    }

    #[test]
    fn combinators_and_attributes() {
        let dom = Dom::parse_html(PAGE);
        assert_eq!(
            all(
                &dom,
                "table.list > tbody > tr:has(td.name) td.name a:last-of-type"
            ),
            ["Game.One-GRP", "Game.Two"]
        );
        assert_eq!(all(&dom, "a[href^=\"/t/\"]"), ["Game.One-GRP", "Game.Two"]);
        assert_eq!(all(&dom, "a[href$='=42']"), ["HD"]);
        assert_eq!(all(&dom, "a[href*=cat]").len(), 2);
        assert_eq!(all(&dom, "a[title]"), ["Game.One-GRP"]);
        assert_eq!(all(&dom, "[lang|=en] p + p"), ["second bold"]);
        assert_eq!(all(&dom, "p ~ span").len(), 1);
        assert_eq!(
            all(&dom, "#t tr.row:first-of-type td.cat"),
            Vec::<String>::new()
        );
        assert_eq!(all(&dom, "td.cat a, TH:nth-child(2)"), ["Name", "HD", "TV"]);
        assert!(all(&dom, "td.CAT").is_empty());
        assert_eq!(all(&dom, "a[TITLE=one i]"), ["Game.One-GRP"]);
    }

    #[test]
    fn pseudo_classes() {
        let dom = Dom::parse_html(PAGE);
        assert_eq!(
            all(&dom, "tr:has(img[src*=freeleech]) td.name a"),
            ["Game.Two"]
        );
        assert_eq!(
            all(&dom, "tr.row:not(:has(img)) td.name a:last-child"),
            ["Game.One-GRP"]
        );
        assert_eq!(all(&dom, "td:contains(\"FREE\")"), ["FREE"]);
        assert_eq!(all(&dom, "p:containsOwn(second)"), ["second bold"]);
        assert_eq!(all(&dom, "tr:nth-child(odd) > th:first-child"), ["Cat"]);
        assert_eq!(all(&dom, "tr:eq(2) td.name a"), ["Game.Two"]);
        assert_eq!(all(&dom, "tr:gt(0) td.cat"), ["HD", "TV"]);
        assert_eq!(all(&dom, "span:empty").len(), 1);
        assert_eq!(all(&dom, "tr:has(> th)").len(), 1);
        assert_eq!(all(&dom, "p:is(:last-of-type) b"), ["bold"]);
        let root = query_selector(&dom, DOCUMENT, ":root").unwrap().unwrap();
        assert_eq!(dom.tag(root), "html");
        let row = query_selector(&dom, DOCUMENT, "tr.row").unwrap().unwrap();
        assert_eq!(
            texts(
                &dom,
                &query_selector_all(&dom, row, ":scope > td.cat a").unwrap()
            ),
            ["HD"]
        );
    }

    #[test]
    fn invalid_selectors_are_errors() {
        assert!(Selector::compile("a[href").is_err());
        assert!(Selector::compile("a:unknown").is_err());
        assert!(Selector::compile("").is_err());
        assert!(Selector::compile("a:nth-child(x)").is_err());
        assert_eq!(parse_nth("-n+3").unwrap(), (-1, 3));
        assert_eq!(parse_nth("2n").unwrap(), (2, 0));
    }
}
