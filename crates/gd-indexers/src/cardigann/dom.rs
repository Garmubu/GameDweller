//! Forgiving HTML (and XML) parser building a small mutable DOM, enough for the Cardigann
//! indexer definitions: void elements, raw-text elements, implied end tags and the implicit
//! `<tbody>` that browsers insert in tables. Ported from cinearr.

/// Index of a node in its [`Dom`].
pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Document,
    Element,
    Text,
    Comment,
}

#[derive(Debug, Clone)]
struct NodeData {
    kind: Kind,
    /// Lower-case tag name of an element.
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

impl NodeData {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            tag: String::new(),
            attrs: Vec::new(),
            text: String::new(),
            parent: None,
            children: Vec::new(),
        }
    }
}

/// A parsed document. Node 0 is the document node.
#[derive(Debug, Clone)]
pub struct Dom {
    nodes: Vec<NodeData>,
}

pub const DOCUMENT: NodeId = 0;

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "keygen", "basefont", "frame",
];

const RAW_TEXT_ELEMENTS: &[&str] = &["script", "style", "textarea", "title", "xmp"];

const BLOCK_CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
    "details",
    "figure",
    "main",
];

impl Dom {
    /// Parses HTML. Never fails.
    pub fn parse_html(source: &str) -> Dom {
        Builder::run(source, false)
    }

    /// Parses XML: no implied tags, tag names compared in lower case.
    pub fn parse_xml(source: &str) -> Dom {
        Builder::run(source, true)
    }

    pub fn kind(&self, id: NodeId) -> Kind {
        self.nodes[id].kind
    }

    pub fn tag(&self, id: NodeId) -> &str {
        &self.nodes[id].tag
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        self.nodes[id].kind == Kind::Element
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    /// Text of a text or comment node.
    pub fn own_text(&self, id: NodeId) -> &str {
        &self.nodes[id].text
    }

    /// Attribute value (names are case-insensitive).
    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.nodes[id]
            .attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Concatenated text of the descendants (DOM `textContent`).
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        let node = &self.nodes[id];
        match node.kind {
            Kind::Text => out.push_str(&node.text),
            Kind::Comment => {}
            _ => {
                for &child in &node.children {
                    self.collect_text(child, out);
                }
            }
        }
    }

    /// Text of the direct text children only.
    pub fn own_text_content(&self, id: NodeId) -> String {
        self.nodes[id]
            .children
            .iter()
            .filter(|&&c| self.nodes[c].kind == Kind::Text)
            .map(|&c| self.nodes[c].text.as_str())
            .collect()
    }

    pub fn element_children(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&c| self.is_element(c))
            .collect()
    }

    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent.filter(|&p| self.is_element(p))
    }

    pub fn previous_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.nodes[id].parent?;
        let mut previous = None;
        for &child in &self.nodes[parent].children {
            if child == id {
                return previous;
            }
            if self.is_element(child) {
                previous = Some(child);
            }
        }
        None
    }

    pub fn next_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.nodes[id].parent?;
        let siblings = &self.nodes[parent].children;
        let position = siblings.iter().position(|&c| c == id)?;
        siblings[position + 1..]
            .iter()
            .copied()
            .find(|&c| self.is_element(c))
    }

    /// Element descendants in document order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.walk(id, &mut out);
        out
    }

    fn walk(&self, id: NodeId, out: &mut Vec<NodeId>) {
        for &child in &self.nodes[id].children {
            if self.is_element(child) {
                out.push(child);
                self.walk(child, out);
            }
        }
    }

    /// Top-most ancestor.
    pub fn root(&self, mut id: NodeId) -> NodeId {
        while let Some(parent) = self.nodes[id].parent {
            id = parent;
        }
        id
    }

    /// Detaches a node from its parent.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.nodes[id].parent.take() {
            self.nodes[parent].children.retain(|&c| c != id);
        }
    }

    /// Moves nodes under `id`.
    pub fn append_children(&mut self, id: NodeId, nodes: &[NodeId]) {
        for &node in nodes {
            if node == id {
                continue;
            }
            self.remove(node);
            self.nodes[node].parent = Some(id);
            self.nodes[id].children.push(node);
        }
    }

    fn add(&mut self, data: NodeData) -> NodeId {
        self.nodes.push(data);
        self.nodes.len() - 1
    }
}

struct Builder {
    dom: Dom,
    stack: Vec<NodeId>,
    xml: bool,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

impl Builder {
    fn run(source: &str, xml: bool) -> Dom {
        let mut builder = Builder {
            dom: Dom {
                nodes: vec![NodeData::new(Kind::Document)],
            },
            stack: vec![DOCUMENT],
            xml,
        };
        builder.parse(source);
        builder.dom
    }

    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(DOCUMENT)
    }

    fn current_tag(&self) -> &str {
        self.dom.tag(self.current())
    }

    fn append_child(&mut self, mut data: NodeData) -> NodeId {
        let parent = self.current();
        data.parent = Some(parent);
        let id = self.dom.add(data);
        self.dom.nodes[parent].children.push(id);
        id
    }

    fn push(&mut self, data: NodeData) -> NodeId {
        let id = self.append_child(data);
        self.stack.push(id);
        id
    }

    fn element(tag: &str) -> NodeData {
        let mut data = NodeData::new(Kind::Element);
        data.tag = tag.to_owned();
        data
    }

    fn has_open(&self, tag: &str, stop_at: &[&str]) -> bool {
        for &id in self.stack.iter().skip(1).rev() {
            let t = self.dom.tag(id);
            if t == tag {
                return true;
            }
            if stop_at.contains(&t) {
                return false;
            }
        }
        false
    }

    fn pop_to(&mut self, tag: &str) {
        for index in (1..self.stack.len()).rev() {
            if self.dom.tag(self.stack[index]) == tag {
                self.stack.truncate(index);
                return;
            }
        }
    }

    fn pop_while(&mut self, tags: &[&str]) {
        while self.stack.len() > 1 && tags.contains(&self.current_tag()) {
            self.stack.pop();
        }
    }

    fn text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = unescape(raw);
        let parent = self.current();
        if let Some(&last) = self.dom.nodes[parent].children.last()
            && self.dom.nodes[last].kind == Kind::Text
        {
            self.dom.nodes[last].text.push_str(&decoded);
            return;
        }
        let mut data = NodeData::new(Kind::Text);
        data.text = decoded;
        self.append_child(data);
    }

    /// Implied end tags before opening `tag` (HTML only).
    fn before_open(&mut self, tag: &str) {
        if self.xml {
            return;
        }
        if BLOCK_CLOSES_P.contains(&tag) && self.has_open("p", &["table", "div", "td", "th", "li"])
        {
            self.pop_to("p");
        }
        match tag {
            "li" => {
                if self.has_open("li", &["ul", "ol"]) {
                    self.pop_to("li");
                }
            }
            "dt" | "dd" => {
                if self.has_open("dt", &["dl"]) {
                    self.pop_to("dt");
                }
                if self.has_open("dd", &["dl"]) {
                    self.pop_to("dd");
                }
            }
            "option" => self.pop_while(&["option"]),
            "optgroup" => self.pop_while(&["option", "optgroup"]),
            "tr" => {
                if self.has_open("tr", &["table"]) {
                    self.pop_to("tr");
                }
                if self.current_tag() == "table" {
                    self.push(Self::element("tbody"));
                }
            }
            "td" | "th" => {
                if self.has_open("td", &["table"]) {
                    self.pop_to("td");
                }
                if self.has_open("th", &["table"]) {
                    self.pop_to("th");
                }
                match self.current_tag() {
                    "table" => {
                        self.push(Self::element("tbody"));
                        self.push(Self::element("tr"));
                    }
                    "tbody" | "thead" | "tfoot" => {
                        self.push(Self::element("tr"));
                    }
                    _ => {}
                }
            }
            "thead" | "tbody" | "tfoot" => {
                while self.has_open("tr", &["table"])
                    || self.has_open("td", &["table"])
                    || self.has_open("th", &["table"])
                {
                    self.pop_while(&["td", "th", "tr"]);
                    if !matches!(self.current_tag(), "td" | "th" | "tr") {
                        break;
                    }
                }
                for section in ["thead", "tbody", "tfoot"] {
                    if self.has_open(section, &["table"]) {
                        self.pop_to(section);
                    }
                }
            }
            _ => {}
        }
    }

    fn parse(&mut self, src: &str) {
        let bytes = src.as_bytes();
        let n = bytes.len();
        let mut i = 0;
        while i < n {
            let Some(lt) = src[i..].find('<') else {
                self.text(&src[i..]);
                return;
            };
            if lt > 0 {
                self.text(&src[i..i + lt]);
            }
            i += lt;
            let rest = &src[i..];
            if let Some(after) = rest.strip_prefix("<!--") {
                let Some(end) = after.find("-->") else {
                    return;
                };
                let mut data = NodeData::new(Kind::Comment);
                data.text = after[..end].to_owned();
                self.append_child(data);
                i += 4 + end + 3;
            } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let mut data = NodeData::new(Kind::Text);
                match after.find("]]>") {
                    Some(end) => {
                        data.text = after[..end].to_owned();
                        self.append_child(data);
                        i += 9 + end + 3;
                    }
                    None => {
                        data.text = after.to_owned();
                        self.append_child(data);
                        return;
                    }
                }
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                let Some(end) = rest.find('>') else {
                    return;
                };
                i += end + 1;
            } else if rest.starts_with("</") {
                let Some(end) = rest.find('>') else {
                    return;
                };
                let name = rest[2..end].trim().to_ascii_lowercase();
                let name = name
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                i += end + 1;
                self.close_tag(&name);
            } else {
                let second = rest.as_bytes().get(1).copied().unwrap_or(0);
                if !second.is_ascii_alphabetic() {
                    self.text("<");
                    i += 1;
                    continue;
                }
                let Some((consumed, tag, attrs, self_closing)) = parse_start_tag(rest) else {
                    self.text(rest);
                    return;
                };
                i += consumed;
                let tag = tag.to_ascii_lowercase();
                self.before_open(&tag);
                let mut data = Self::element(&tag);
                data.attrs = attrs;
                if (!self.xml && VOID_ELEMENTS.contains(&tag.as_str())) || self_closing {
                    self.append_child(data);
                    continue;
                }
                let element = self.push(data);
                if !self.xml && RAW_TEXT_ELEMENTS.contains(&tag.as_str()) {
                    let closing = format!("</{tag}");
                    let Some(close) = find_ignore_case(&src[i..], &closing) else {
                        let mut text = NodeData::new(Kind::Text);
                        text.text = src[i..].to_owned();
                        text.parent = Some(element);
                        let id = self.dom.add(text);
                        self.dom.nodes[element].children.push(id);
                        return;
                    };
                    let mut raw = src[i..i + close].to_owned();
                    if tag == "textarea" || tag == "title" {
                        raw = unescape(&raw);
                    }
                    if !raw.is_empty() {
                        let mut text = NodeData::new(Kind::Text);
                        text.text = raw;
                        text.parent = Some(element);
                        let id = self.dom.add(text);
                        self.dom.nodes[element].children.push(id);
                    }
                    i += close;
                    let Some(gt) = src[i..].find('>') else {
                        return;
                    };
                    i += gt + 1;
                    self.stack.pop();
                }
            }
        }
    }

    fn close_tag(&mut self, name: &str) {
        if !self.xml {
            match name {
                "p" => {
                    if !self.has_open("p", &["div", "td", "th", "table", "li"]) {
                        // </p> without <p>
                        self.append_child(Self::element("p"));
                        return;
                    }
                }
                "br" => {
                    self.append_child(Self::element("br"));
                    return;
                }
                "table" => {
                    if self.has_open("table", &[]) {
                        self.pop_to("table");
                    }
                    return;
                }
                "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" => {
                    if self.has_open(name, &["table"]) {
                        self.pop_to(name);
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.has_open(name, &[]) {
            self.pop_to(name);
        }
    }
}

fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

type StartTag = (usize, String, Vec<(String, String)>, bool);

/// Parses `<tag attr=... >`: bytes consumed, tag, attributes, self-closing.
fn parse_start_tag(s: &str) -> Option<StartTag> {
    let b = s.as_bytes();
    let mut i = 1;
    while i < b.len() && !is_space(b[i]) && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    let tag = s[1..i].to_owned();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    while i < b.len() {
        while i < b.len() && is_space(b[i]) {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        if b[i] == b'>' {
            return Some((i + 1, tag, attrs, self_closing));
        }
        if b[i] == b'/' {
            self_closing = b.get(i + 1) == Some(&b'>');
            i += 1;
            continue;
        }
        let name_start = i;
        while i < b.len()
            && !is_space(b[i])
            && b[i] != b'='
            && b[i] != b'>'
            && !(b[i] == b'/' && b.get(i + 1) == Some(&b'>'))
        {
            i += 1;
        }
        let name = s[name_start..i].to_ascii_lowercase();
        while i < b.len() && is_space(b[i]) {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && is_space(b[i]) {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i] as char;
                let end = s[i + 1..].find(quote)?;
                value = s[i + 1..i + 1 + end].to_owned();
                i += end + 2;
            } else {
                let value_start = i;
                while i < b.len() && !is_space(b[i]) && b[i] != b'>' {
                    i += 1;
                }
                value = s[value_start..i].to_owned();
            }
            value = unescape(&value);
        }
        if !name.is_empty() && !attrs.iter().any(|(n, _)| *n == name) {
            attrs.push((name, value));
        }
    }
    None
}

/// Latin-1 entity names, from U+00A0 to U+00FF.
const LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

const OTHER_ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("bull", '•'),
    ("trade", '™'),
    ("euro", '€'),
    ("dagger", '†'),
    ("Dagger", '‡'),
    ("permil", '‰'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("OElig", 'Œ'),
    ("oelig", 'œ'),
    ("Scaron", 'Š'),
    ("scaron", 'š'),
    ("Yuml", 'Ÿ'),
    ("fnof", 'ƒ'),
    ("circ", 'ˆ'),
    ("tilde", '˜'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("zwnj", '\u{200c}'),
    ("zwj", '\u{200d}'),
    ("lrm", '\u{200e}'),
    ("rlm", '\u{200f}'),
    ("larr", '←'),
    ("rarr", '→'),
    ("uarr", '↑'),
    ("darr", '↓'),
    ("hearts", '♥'),
    ("star", '☆'),
];

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    if let Some(position) = LATIN1.iter().position(|n| *n == name) {
        return char::from_u32(0xA0 + position as u32);
    }
    OTHER_ENTITIES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
}

/// Decodes HTML character references (`&amp;`, `&#233;`, `&eacute;`...).
pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(after.len());
        let name = &after[..end];
        let terminated = after[end..].starts_with(';');
        match entity(name) {
            Some(c)
                if terminated
                    || name.starts_with('#')
                    || matches!(name, "amp" | "lt" | "gt" | "quot" | "nbsp") =>
            {
                out.push(c);
                rest = &after[end + usize::from(terminated)..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Escapes text for HTML.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(dom: &Dom, tag: &str) -> NodeId {
        dom.descendants(DOCUMENT)
            .into_iter()
            .find(|&id| dom.tag(id) == tag)
            .unwrap()
    }

    #[test]
    fn tables_get_their_implicit_tbody() {
        let dom =
            Dom::parse_html("<table class=list><tr><td>a<td>b</table><p>after<div>block</div>");
        let table = first(&dom, "table");
        let tbody = dom.element_children(table);
        assert_eq!(tbody.len(), 1);
        assert_eq!(dom.tag(tbody[0]), "tbody");
        let row = dom.element_children(tbody[0])[0];
        assert_eq!(dom.element_children(row).len(), 2);
        assert_eq!(dom.attr(table, "CLASS"), Some("list"));
        // <div> closes the open <p>
        let p = first(&dom, "p");
        assert_eq!(dom.text_content(p), "after");
    }

    #[test]
    fn entities_raw_text_and_void_elements() {
        let dom = Dom::parse_html(
            "<div title=\"a &amp; b\">caf&eacute; &lt;3 &#233; &#x41; R&D<br><img src=x><script>if (a<b) {}</script></div>",
        );
        let div = first(&dom, "div");
        assert_eq!(dom.attr(div, "title"), Some("a & b"));
        assert_eq!(dom.text_content(div), "café <3 é A R&Dif (a<b) {}");
        assert_eq!(dom.element_children(div).len(), 3);
    }

    #[test]
    fn mutations() {
        let mut dom = Dom::parse_html("<ul><li>a</li><li>b</li><li>c</li></ul>");
        let items = dom.element_children(first(&dom, "ul"));
        dom.remove(items[1]);
        assert_eq!(dom.text_content(first(&dom, "ul")), "ac");
        let children = dom.children(items[2]).to_vec();
        dom.append_children(items[0], &children);
        assert_eq!(dom.text_content(items[0]), "ac");
        assert_eq!(dom.previous_element_sibling(items[2]), Some(items[0]));
        assert_eq!(dom.next_element_sibling(items[0]), Some(items[2]));
    }

    #[test]
    fn xml_keeps_structure() {
        let dom = Dom::parse_xml("<rss><item><title>A</title><td>x</td></item></rss>");
        let item = first(&dom, "item");
        assert_eq!(dom.element_children(item).len(), 2);
        assert_eq!(unescape("a &amp b &unknown; &"), "a & b &unknown; &");
    }
}
