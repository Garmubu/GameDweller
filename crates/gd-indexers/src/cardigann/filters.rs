//! Cardigann filters (`CardigannBase.ApplyFilters`) and the number helpers of Prowlarr's
//! `ParseUtil`.

use super::dates;
use super::definition::Filter;
use super::dom;
use super::json;
use super::template::{Vars, apply_template, cached_regex, regex_replace_all};

/// Applies the filters in order.
pub fn apply_filters(data: &str, filters: &[Filter], vars: &Vars) -> Result<String, String> {
    apply_filters_at(data, filters, vars, dates::now())
}

/// [`apply_filters`] with an explicit current time (tests).
pub fn apply_filters_at(
    data: &str,
    filters: &[Filter],
    vars: &Vars,
    now: i64,
) -> Result<String, String> {
    let mut data = data.to_owned();
    for filter in filters {
        let args = &filter.args;
        let need = |n: usize| -> Result<(), String> {
            if args.len() < n {
                Err(format!("the {} filter needs {n} arguments", filter.name))
            } else {
                Ok(())
            }
        };
        data = match filter.name.as_str() {
            "querystring" => argument_from_query_string(&data, filter.arg()),
            "timeparse" | "dateparse" => match dates::parse_go_layout(&data, filter.arg(), now) {
                Some(t) => dates::format_rfc1123z(t),
                None => data,
            },
            "regexp" => {
                let regex = cached_regex(filter.arg())?;
                match regex.captures(&data).map_err(|e| e.to_string())? {
                    Some(captures) => captures
                        .get(1)
                        .map(|m| m.as_str().to_owned())
                        .unwrap_or_default(),
                    None => String::new(),
                }
            }
            "re_replace" => {
                need(2)?;
                let replacement = apply_template(&args[1], vars, None)?;
                regex_replace_all(&args[0], &data, &replacement)?
            }
            "split" => {
                need(2)?;
                let Some(separator) = args[0].chars().next() else {
                    return Err("the split filter needs a separator".into());
                };
                let parts: Vec<&str> = data.split(separator).collect();
                let position: i64 = args[1]
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid split index {:?}", args[1]))?;
                let position = if position < 0 {
                    position + parts.len() as i64
                } else {
                    position
                };
                usize::try_from(position)
                    .ok()
                    .and_then(|p| parts.get(p))
                    .ok_or("split index out of range")?
                    .to_string()
            }
            "replace" => {
                need(2)?;
                let to = apply_template(&args[1], vars, None)?;
                if args[0].is_empty() {
                    data
                } else {
                    data.replace(&args[0], &to)
                }
            }
            "trim" => match filter.arg().chars().next() {
                Some(cut) => data.trim_matches(cut).to_owned(),
                None => data.trim().to_owned(),
            },
            "prepend" => apply_template(filter.arg(), vars, None)? + &data,
            "append" => data + &apply_template(filter.arg(), vars, None)?,
            "tolower" => data.to_lowercase(),
            "toupper" => data.to_uppercase(),
            "base64decode" => {
                let normalized: String = data
                    .trim()
                    .chars()
                    .map(|c| match c {
                        '-' => '+',
                        '_' => '/',
                        c => c,
                    })
                    .collect();
                let bytes =
                    base64_decode(normalized.trim_end_matches('=')).ok_or("invalid base64 text")?;
                String::from_utf8_lossy(&bytes).into_owned()
            }
            "base64encode" => base64_encode_url(data.as_bytes()),
            "urldecode" => query_unescape(&data).unwrap_or(data),
            "urlencode" => query_escape(&data),
            "htmldecode" => dom::unescape(&data),
            "htmlencode" => dom::escape(&data),
            "timeago" | "reltime" => dates::format_rfc1123z(
                dates::from_time_ago(&data, now)
                    .ok_or_else(|| format!("unreadable relative date {data:?}"))?,
            ),
            "fuzzytime" => dates::format_rfc1123z(
                dates::from_unknown(&data, filter.arg(), now)
                    .ok_or_else(|| format!("unreadable date {data:?}"))?,
            ),
            "validfilename" => data
                .chars()
                .map(|c| {
                    if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 {
                        '_'
                    } else {
                        c
                    }
                })
                .collect(),
            "diacritics" => {
                if filter.arg() != "replace" {
                    return Err("unsupported diacritics filter argument".into());
                }
                remove_accents(&data)
            }
            "jsonjoinarray" => {
                need(2)?;
                let value: serde_json::Value =
                    serde_json::from_str(&data).map_err(|e| e.to_string())?;
                let path = args[0].trim_start_matches("$.");
                let token = json::select(&value, path)
                    .ok_or_else(|| format!("jsonjoinarray: path {:?} not found", args[0]))?;
                match token {
                    serde_json::Value::Array(items) => items
                        .iter()
                        .map(json::to_text)
                        .collect::<Vec<_>>()
                        .join(&args[1]),
                    _ => String::new(),
                }
            }
            "validate" => {
                let delimiters = |c: char| ",  /)(.;[]\"|:".contains(c);
                let valid: Vec<String> = filter
                    .arg()
                    .to_lowercase()
                    .split(delimiters)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                let lower = data.to_lowercase();
                let have: Vec<&str> = lower.split(delimiters).filter(|s| !s.is_empty()).collect();
                let mut out: Vec<String> = Vec::new();
                for v in &valid {
                    if have.iter().any(|h| h.trim() == v.trim()) && !out.contains(v) {
                        out.push(v.clone());
                    }
                }
                out.join(", ")
            }
            // debugging aids and unknown filters leave the value unchanged
            _ => data,
        };
    }
    Ok(data)
}

fn argument_from_query_string(url: &str, argument: &str) -> String {
    let Some(start) = url.find('?') else {
        return String::new();
    };
    let query = url[start + 1..].split('#').next().unwrap_or_default();
    for pair in query.split(['&', ';']) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if query_unescape(key).as_deref() == Some(argument) {
            return query_unescape(value).unwrap_or_default();
        }
    }
    String::new()
}

/// URL query encoding (`url.QueryEscape` of Go): spaces become `+`.
pub fn query_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Percent-encodes bytes already encoded in the site's character set.
pub fn query_escape_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for &byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Decodes `url.QueryUnescape` text (`+` is a space). `None` on a malformed escape.
pub fn query_unescape(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            other => out.push(other),
        }
        i += 1;
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let value = BASE64.iter().position(|b| *b == c)? as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn base64_encode_url(bytes: &[u8]) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        let count = chunk.len() + 1;
        for i in 0..count {
            out.push(alphabet[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Replaces accented letters by their base letter.
pub fn remove_accents(text: &str) -> String {
    const MAP: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("ÀÁÂÃÄÅĀĂĄ", 'A'),
        ("çćĉċč", 'c'),
        ("ÇĆĈĊČ", 'C'),
        ("ďđ", 'd'),
        ("ĎĐ", 'D'),
        ("èéêëēĕėęě", 'e'),
        ("ÈÉÊËĒĔĖĘĚ", 'E'),
        ("ĝğġģ", 'g'),
        ("ĜĞĠĢ", 'G'),
        ("ìíîïĩīĭįı", 'i'),
        ("ÌÍÎÏĨĪĬĮİ", 'I'),
        ("ñńņňŉ", 'n'),
        ("ÑŃŅŇ", 'N'),
        ("òóôõöøōŏő", 'o'),
        ("ÒÓÔÕÖØŌŎŐ", 'O'),
        ("ŕŗř", 'r'),
        ("ŔŖŘ", 'R'),
        ("śŝşš", 's'),
        ("ŚŜŞŠ", 'S'),
        ("ţťŧ", 't'),
        ("ŢŤŦ", 'T'),
        ("ùúûüũūŭůűų", 'u'),
        ("ÙÚÛÜŨŪŬŮŰŲ", 'U'),
        ("ýÿŷ", 'y'),
        ("ÝŸŶ", 'Y'),
        ("źżž", 'z'),
        ("ŹŻŽ", 'Z'),
    ];
    text.chars()
        .map(|c| {
            MAP.iter()
                .find(|(accented, _)| accented.contains(c))
                .map_or(c, |(_, base)| *base)
        })
        .collect()
}

/// Keeps digits and separators, then reads `1.234` or `1,234` as thousands for integers.
fn normalize_number(text: &str, integer: bool) -> String {
    let v: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    let v = v.trim().to_owned();
    if integer {
        if v.contains(',') && v.contains('.') {
            return v;
        }
        if v.is_empty() {
            return "0".into();
        }
        return v.replace(['.', ','], "");
    }
    if v.is_empty() {
        return "0".into();
    }
    let v = v.replace(',', ".");
    if v.matches('.').count() > 1
        && let Some(last) = v.rfind('.')
    {
        return format!("{}{}", v[..last].replace('.', ""), &v[last..]);
    }
    v
}

/// Loosely formatted decimal (`1,5`, `1 234.5`).
pub fn coerce_double(text: &str) -> f64 {
    normalize_number(text, false).parse().unwrap_or(0.0)
}

/// Loosely formatted integer (`1 234`, `1.234`).
pub fn coerce_int(text: &str) -> i64 {
    let mut v = normalize_number(text, true);
    if v.contains(',') && v.contains('.') {
        v = v.replace([',', '.'], "");
    }
    v.parse().unwrap_or(0)
}

/// First run of digits.
pub fn long_from_string(text: &str) -> i64 {
    text.chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// Size in bytes of `1.4 GB`, `700 MiB`, `1,2 Go`.
pub fn get_bytes(text: &str) -> i64 {
    let unit: String = text.chars().filter(|c| c.is_alphabetic()).collect();
    let value = coerce_double(text);
    let unit = unit.replace('i', "").to_lowercase();
    let unit = unit
        .replace("ko", "kb")
        .replace("mo", "mb")
        .replace("go", "gb")
        .replace("to", "tb");
    let factor = if unit.contains("kb") {
        1024.0
    } else if unit.contains("mb") {
        1024.0 * 1024.0
    } else if unit.contains("gb") {
        1024.0 * 1024.0 * 1024.0
    } else if unit.contains("tb") {
        1024.0 * 1024.0 * 1024.0 * 1024.0
    } else {
        return value.round() as i64;
    };
    (value * factor) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(name: &str, args: &[&str]) -> Filter {
        Filter {
            name: name.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    fn run(data: &str, filters: &[Filter]) -> String {
        apply_filters_at(data, filters, &Vars::new(), 1_710_082_800).unwrap()
    }

    #[test]
    fn text_filters() {
        assert_eq!(
            run("cat=42&x=1", &[filter("regexp", &[r"cat=(\d+)"])]),
            "42"
        );
        assert_eq!(run("no", &[filter("regexp", &[r"cat=(\d+)"])]), "");
        assert_eq!(run("a  b", &[filter("re_replace", &[r"\s+", "."])]), "a.b");
        assert_eq!(run("a/b/c", &[filter("split", &["/", "-1"])]), "c");
        assert!(apply_filters("a", &[filter("split", &["/", "4"])], &Vars::new()).is_err());
        assert_eq!(run("x-y", &[filter("replace", &["-", " "])]), "x y");
        assert_eq!(run("**a**", &[filter("trim", &["*"])]), "a");
        assert_eq!(run(" a ", &[filter("trim", &[])]), "a");
        assert_eq!(
            run(
                "b",
                &[
                    filter("prepend", &["a"]),
                    filter("append", &["c"]),
                    filter("toupper", &[])
                ]
            ),
            "ABC"
        );
        assert_eq!(
            run("/d.php?id=5&n=a+b", &[filter("querystring", &["n"])]),
            "a b"
        );
        assert_eq!(run("aGVsbG8", &[filter("base64decode", &[])]), "hello");
        assert_eq!(run("hello", &[filter("base64encode", &[])]), "aGVsbG8");
        assert_eq!(run("a%20b", &[filter("urldecode", &[])]), "a b");
        assert_eq!(run("a b&", &[filter("urlencode", &[])]), "a+b%26");
        assert_eq!(run("&lt;b&gt;", &[filter("htmldecode", &[])]), "<b>");
        assert_eq!(
            run("Pokémon", &[filter("diacritics", &["replace"])]),
            "Pokemon"
        );
        assert_eq!(run("a:b?", &[filter("validfilename", &[])]), "a_b_");
        assert_eq!(
            run(
                "MULTi.FRENCH.1080p",
                &[filter("validate", &["french, english, multi"])]
            ),
            "french, multi"
        );
        assert_eq!(
            run(
                r#"{"a":[{"n":"x"},"y",3]}"#,
                &[filter("jsonjoinarray", &["$.a", "|"])]
            ),
            r#"{"n":"x"}|y|3"#
        );
        assert_eq!(run("same", &[filter("unknownfilter", &[])]), "same");
    }

    #[test]
    fn date_filters() {
        assert_eq!(
            run(
                "2024-03-01 12:30",
                &[filter("dateparse", &["2006-01-02 15:04"])]
            ),
            "Fri, 01 Mar 2024 12:30:00 +0000"
        );
        assert_eq!(
            run("unparsable", &[filter("dateparse", &["2006-01-02"])]),
            "unparsable"
        );
        assert_eq!(
            run("1 hour ago", &[filter("timeago", &[])]),
            "Sun, 10 Mar 2024 14:00:00 +0000"
        );
        assert_eq!(
            run("Mar 1, 2024", &[filter("fuzzytime", &[])]),
            "Fri, 01 Mar 2024 00:00:00 +0000"
        );
    }

    #[test]
    fn numbers_and_sizes() {
        let gib = |v: f64| (v * 1024.0 * 1024.0 * 1024.0) as i64;
        assert_eq!(get_bytes("1.4 GB"), gib(1.4));
        assert_eq!(get_bytes("700 MiB"), 700 << 20);
        assert_eq!(get_bytes("2,5 Go"), gib(2.5));
        assert_eq!(get_bytes("1,234.5 MB"), (1234.5 * 1024.0 * 1024.0) as i64);
        assert_eq!(get_bytes("512 KB"), 512 << 10);
        assert_eq!(get_bytes("1234"), 1234);
        assert_eq!(coerce_int("1 234"), 1234);
        assert_eq!(coerce_int("1.234"), 1234);
        assert_eq!(coerce_int("1,234.5"), 12345);
        assert_eq!(coerce_int(""), 0);
        assert!((coerce_double("0,5") - 0.5).abs() < 1e-9);
        assert_eq!(long_from_string("tt0012345 x"), 12345);
    }
}
