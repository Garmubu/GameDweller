//! Text cleanup for descriptions coming from metadata sources.
//!
//! Descriptions are never rendered as HTML in the interface: tags are removed and entities
//! decoded here.

/// Removes HTML tags, decodes common entities and collapses whitespace.
pub fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "br" | "p" | "li" | "h1" | "h2" | "h3" | "div"
                ) {
                    text.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => text.push(c),
        }
    }
    let decoded = decode_entities(&text);
    collapse_whitespace(&decoded)
}

fn collapse_whitespace(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if lines.last().is_some_and(|last| !last.is_empty()) {
                lines.push(String::new());
            }
        } else {
            lines.push(collapsed);
        }
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

/// Decodes named entities used by the Steam Store and numeric entities.
pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(end) = after.find(';').filter(|&end| end <= 10) else {
            out.push('&');
            rest = &after[1..];
            continue;
        };
        let entity = &after[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "rsquo" => Some('’'),
            "lsquo" => Some('‘'),
            "rdquo" => Some('”'),
            "ldquo" => Some('“'),
            "eacute" => Some('é'),
            "egrave" => Some('è'),
            "agrave" => Some('à'),
            "ccedil" => Some('ç'),
            "trade" => Some('™'),
            "reg" => Some('®'),
            "copy" => Some('©'),
            _ => numeric_entity(entity),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn numeric_entity(entity: &str) -> Option<char> {
    let number = entity.strip_prefix('#')?;
    let code = if let Some(hex) = number
        .strip_prefix('x')
        .or_else(|| number.strip_prefix('X'))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        number.parse().ok()?
    };
    char::from_u32(code)
}

/// Normalized form of a title used to compare titles from different sources.
pub fn comparable_title(title: &str) -> String {
    title
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() {
                Some(c.to_lowercase().next().unwrap_or(c))
            } else if c.is_whitespace() {
                Some(' ')
            } else {
                None
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_and_decodes_entities() {
        let html = "<p>Un <strong>jeu</strong> d&#39;aventure &amp; de r&eacute;flexion&nbsp;!</p><br/>Suite";
        assert_eq!(
            plain_text(html),
            "Un jeu d'aventure & de réflexion !\n\nSuite"
        );
    }

    #[test]
    fn keeps_lone_ampersands() {
        assert_eq!(
            decode_entities("Tom & Jerry &unknown; &#x41;"),
            "Tom & Jerry &unknown; A"
        );
    }

    #[test]
    fn collapses_blank_lines() {
        assert_eq!(plain_text("a<br><br><br>b\n\n\n"), "a\n\nb");
    }

    #[test]
    fn comparable_titles() {
        assert_eq!(
            comparable_title("Half-Life 2: Episode One"),
            "halflife 2 episode one"
        );
        assert_eq!(comparable_title("  The  Witcher® 3 "), "the witcher 3");
    }
}
