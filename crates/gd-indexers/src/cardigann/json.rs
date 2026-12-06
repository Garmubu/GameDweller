//! JSON selection for the JSON indexer answers: a subset of Json.NET `SelectToken`
//! (`data.movies`, `[0]`, `['key']`) and the `:has`, `:not` and `:contains` row filters of
//! Prowlarr.

use serde_json::Value;

/// Splits a path into segments (`a.b[0]['c d']` → `a`, `b`, `[0]`, `['c d']`).
fn split_path(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = path.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '.' => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            '[' => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
                match path[i..].find(']') {
                    Some(end) => {
                        out.push(path[i..i + end + 1].to_owned());
                        while chars.peek().is_some_and(|(j, _)| *j <= i + end) {
                            chars.next();
                        }
                    }
                    None => {
                        current.push_str(&path[i..]);
                        break;
                    }
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Selects a token. An empty path is the value itself.
pub fn select<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let path = path.trim().trim_start_matches('$').trim_start_matches('.');
    let mut current = value;
    for segment in split_path(path) {
        current = if let Some(inner) = segment.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if inner.starts_with(['\'', '"']) {
                current.as_object()?.get(inner.trim_matches(['\'', '"']))?
            } else {
                let array = current.as_array()?;
                let index: i64 = inner.trim().parse().ok()?;
                let index = if index < 0 {
                    index + array.len() as i64
                } else {
                    index
                };
                array.get(usize::try_from(index).ok()?)?
            }
        } else {
            current.as_object()?.get(&segment)?
        };
    }
    Some(current)
}

/// Text of a token, as Prowlarr shows it: booleans `True`/`False`, arrays joined with commas.
pub fn to_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && n.is_f64()
                && f.fract() == 0.0
                && f.abs() < 1e15
            {
                return format!("{}", f as i64);
            }
            n.to_string()
        }
        Value::Array(items) => items.iter().map(to_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => value.to_string(),
    }
}

/// `:name(argument)` filters following a path.
fn parse_filters(mut s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while s.starts_with(':') {
        let Some(open) = s.find('(') else {
            break;
        };
        let name = s[1..open].to_owned();
        let mut depth = 0;
        let mut end = None;
        for (i, c) in s[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            break;
        };
        out.push((name, s[open + 1..end].to_owned()));
        s = &s[end + 1..];
    }
    out
}

/// Resolves a field selector with its filters (`JsonParseFieldSelector`): the path of the
/// token when every filter passes.
pub fn field_selector(value: &Value, selector: &str) -> Option<String> {
    let base = selector.split(':').next().unwrap_or_default();
    let current = if base.trim().is_empty() {
        value
    } else {
        select(value, base)?
    };
    for (name, argument) in parse_filters(&selector[base.len()..]) {
        match name.as_str() {
            "has" => {
                field_selector(current, &argument)?;
            }
            "not" => {
                if field_selector(current, &argument).is_some() {
                    return None;
                }
            }
            "contains" => {
                if !current.to_string().contains(&argument) && !to_text(current).contains(&argument)
                {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(base.to_owned())
}

/// Rows of a JSON answer (`JsonParseRowsSelector`): the array at the selector's path, minus
/// the rows rejected by its filters. `None` when the path does not exist.
pub fn rows<'a>(value: &'a Value, selector: &str) -> Result<Vec<&'a Value>, String> {
    let base = selector.split(':').next().unwrap_or_default();
    let token =
        select(value, base).ok_or_else(|| format!("JSON row selector {base:?} not found"))?;
    let filter = &selector[base.len()..];
    match token {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => Ok(items
            .iter()
            .filter(|row| field_selector(row, filter).is_some())
            .collect()),
        _ => Err(format!("JSON row selector {base:?} is not an array")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection() {
        let value: Value = serde_json::from_str(
            r#"{"data":{"movies":[{"title":"A","torrents":[{"q":"1080p","seeds":5,"free":true}]},{"title":"B","hidden":1}]},"rate":1.0,"size":1.85}"#,
        )
        .unwrap();
        assert_eq!(
            to_text(select(&value, "data.movies[0].title").unwrap()),
            "A"
        );
        assert_eq!(
            to_text(select(&value, "$.data.movies[-1]['title']").unwrap()),
            "B"
        );
        assert_eq!(
            to_text(select(&value, "data.movies[0].torrents[0].seeds").unwrap()),
            "5"
        );
        assert_eq!(
            to_text(select(&value, "data.movies[0].torrents[0].free").unwrap()),
            "True"
        );
        assert_eq!(to_text(select(&value, "rate").unwrap()), "1");
        assert_eq!(to_text(select(&value, "size").unwrap()), "1.85");
        assert!(select(&value, "data.series").is_none());
        let rows = rows(&value, "data.movies:not(:has(hidden))").unwrap();
        assert_eq!(rows.len(), 1);
        assert!(field_selector(rows[0], "title:contains(A)").is_some());
        assert!(field_selector(rows[0], "title:contains(Z)").is_none());
        assert!(super::rows(&value, "rate").is_err());
    }
}
