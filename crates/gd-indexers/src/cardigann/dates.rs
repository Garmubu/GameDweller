//! Dates of the indexer pages: Go layouts (`dateparse`), relative dates (`timeago`) and
//! guessed formats (`fuzzytime`), ported from Prowlarr's `DateTimeUtil` through cinearr.
//!
//! Dates are Unix timestamps in seconds (UTC). Between filters they travel as RFC 1123 text
//! with a numeric zone, like in Prowlarr.

use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Current Unix time in seconds.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian calendar).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date (year, month, day) of a day number since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Year of a timestamp.
pub fn year_of(timestamp: i64) -> i64 {
    civil_from_days(timestamp.div_euclid(DAY)).0
}

/// RFC 1123 text with a numeric zone: `Mon, 02 Jan 2006 15:04:05 +0000`.
pub fn format_rfc1123z(timestamp: i64) -> String {
    let days = timestamp.div_euclid(DAY);
    let seconds = timestamp.rem_euclid(DAY);
    let (year, month, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7) as usize;
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
        &WEEKDAYS[weekday][..3],
        day,
        &MONTHS[(month - 1) as usize][..3],
        year,
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// Parsed components of a date.
#[derive(Debug, Default, Clone, Copy)]
struct Parts {
    year: Option<i64>,
    month: Option<i64>,
    day: Option<i64>,
    hour: i64,
    minute: i64,
    second: i64,
    pm: Option<bool>,
    offset: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chunk {
    LongMonth,
    Month,
    NumMonth,
    ZeroMonth,
    LongWeekday,
    Weekday,
    Day,
    UnderDay,
    ZeroDay,
    YearDay,
    Hour,
    Hour12,
    ZeroHour12,
    Minute,
    ZeroMinute,
    Second,
    ZeroSecond,
    LongYear,
    Year,
    PmUpper,
    PmLower,
    TzAbbrev,
    /// Numeric zone; `z` accepts `Z` for UTC; `colons` and `seconds` describe the format.
    Zone {
        z: bool,
    },
    /// Fractional seconds with this many digits (`.000` or `.999`).
    Fraction,
}

/// Next standard chunk of a Go layout: (literal prefix, chunk, rest).
fn next_chunk(layout: &str) -> (&str, Option<(Chunk, usize)>) {
    let b = layout.as_bytes();
    let starts = |i: usize, s: &str| layout[i..].starts_with(s);
    for i in 0..b.len() {
        if !layout.is_char_boundary(i) {
            continue;
        }
        let found = match b[i] {
            b'J' if starts(i, "January") => Some((Chunk::LongMonth, 7)),
            b'J' if starts(i, "Jan") => Some((Chunk::Month, 3)),
            b'M' if starts(i, "Monday") => Some((Chunk::LongWeekday, 6)),
            b'M' if starts(i, "Mon") => Some((Chunk::Weekday, 3)),
            b'M' if starts(i, "MST") => Some((Chunk::TzAbbrev, 3)),
            b'0' if starts(i, "002") => Some((Chunk::YearDay, 3)),
            b'0' if i + 1 < b.len() && (b'1'..=b'6').contains(&b[i + 1]) => Some((
                match b[i + 1] {
                    b'1' => Chunk::ZeroMonth,
                    b'2' => Chunk::ZeroDay,
                    b'3' => Chunk::ZeroHour12,
                    b'4' => Chunk::ZeroMinute,
                    b'5' => Chunk::ZeroSecond,
                    _ => Chunk::Year,
                },
                2,
            )),
            b'1' if starts(i, "15") => Some((Chunk::Hour, 2)),
            b'1' => Some((Chunk::NumMonth, 1)),
            b'2' if starts(i, "2006") => Some((Chunk::LongYear, 4)),
            b'2' => Some((Chunk::Day, 1)),
            b'_' if starts(i, "__2") => Some((Chunk::YearDay, 3)),
            b'_' if starts(i, "_2") => Some((Chunk::UnderDay, 2)),
            b'3' => Some((Chunk::Hour12, 1)),
            b'4' => Some((Chunk::Minute, 1)),
            b'5' => Some((Chunk::Second, 1)),
            b'P' if starts(i, "PM") => Some((Chunk::PmUpper, 2)),
            b'p' if starts(i, "pm") => Some((Chunk::PmLower, 2)),
            b'-' | b'Z' => {
                let z = b[i] == b'Z';
                let sign = if z { "Z" } else { "-" };
                ["070000", "07:00:00", "0700", "07:00", "07"]
                    .iter()
                    .find(|f| starts(i, &format!("{sign}{f}")))
                    .map(|f| (Chunk::Zone { z }, f.len() + 1))
            }
            b'.' | b',' => {
                let digits = b[i + 1..]
                    .iter()
                    .take_while(|c| **c == b'0' || **c == b'9')
                    .count();
                let homogeneous =
                    digits > 0 && b[i + 1..i + 1 + digits].iter().all(|c| *c == b[i + 1]);
                let followed_by_digit = b.get(i + 1 + digits).is_some_and(u8::is_ascii_digit);
                (homogeneous && !followed_by_digit).then_some((Chunk::Fraction, digits + 1))
            }
            _ => None,
        };
        if let Some(found) = found {
            return (&layout[..i], Some(found));
        }
    }
    (layout, None)
}

fn take_digits(value: &str, min: usize, max: usize) -> Option<(i64, &str)> {
    let count = value
        .bytes()
        .take(max)
        .take_while(u8::is_ascii_digit)
        .count();
    if count < min {
        return None;
    }
    Some((value[..count].parse().ok()?, &value[count..]))
}

fn take_name<'a>(value: &'a str, names: &[&str], short: bool) -> Option<(i64, &'a str)> {
    for (index, name) in names.iter().enumerate() {
        let name = if short { &name[..3] } else { name };
        if value.len() >= name.len()
            && value.is_char_boundary(name.len())
            && value[..name.len()].eq_ignore_ascii_case(name)
        {
            return Some((index as i64, &value[name.len()..]));
        }
    }
    None
}

/// Parses `value` with a Go layout (`2006-01-02 15:04:05`).
fn parse_parts(value: &str, layout: &str) -> Option<Parts> {
    let mut parts = Parts::default();
    let mut value = value;
    let mut layout = layout;
    loop {
        let (prefix, chunk) = next_chunk(layout);
        // literal text: spaces are flexible, other characters must match
        let mut v = value;
        for c in prefix.chars() {
            if c == ' ' {
                if !v.starts_with(' ') {
                    return None;
                }
                v = v.trim_start_matches(' ');
            } else {
                v = v.strip_prefix(c)?;
            }
        }
        value = v;
        let Some((chunk, length)) = chunk else {
            break;
        };
        layout = &layout[prefix.len() + length..];
        value = match chunk {
            Chunk::LongMonth => {
                let (m, rest) = take_name(value, &MONTHS, false)?;
                parts.month = Some(m + 1);
                rest
            }
            Chunk::Month => {
                let (m, rest) = take_name(value, &MONTHS, true)?;
                // "Sept" and longer names are also accepted
                let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                parts.month = Some(m + 1);
                rest
            }
            Chunk::NumMonth | Chunk::ZeroMonth => {
                let min = if chunk == Chunk::ZeroMonth { 2 } else { 1 };
                let (m, rest) = take_digits(value, min, 2)?;
                parts.month = Some(m);
                rest
            }
            Chunk::LongWeekday => take_name(value, &WEEKDAYS, false)?.1,
            Chunk::Weekday => take_name(value, &WEEKDAYS, true)?.1,
            Chunk::Day | Chunk::ZeroDay | Chunk::UnderDay => {
                let v = if chunk == Chunk::UnderDay {
                    value.strip_prefix(' ').unwrap_or(value)
                } else {
                    value
                };
                let min = if chunk == Chunk::ZeroDay { 2 } else { 1 };
                let (d, rest) = take_digits(v, min, 2)?;
                parts.day = Some(d);
                rest
            }
            Chunk::YearDay => take_digits(value.trim_start_matches(' '), 1, 3)?.1,
            Chunk::Hour => {
                let (h, rest) = take_digits(value, 1, 2)?;
                parts.hour = h;
                rest
            }
            Chunk::Hour12 | Chunk::ZeroHour12 => {
                let min = if chunk == Chunk::ZeroHour12 { 2 } else { 1 };
                let (h, rest) = take_digits(value, min, 2)?;
                parts.hour = h;
                rest
            }
            Chunk::Minute | Chunk::ZeroMinute => {
                let min = if chunk == Chunk::ZeroMinute { 2 } else { 1 };
                let (m, rest) = take_digits(value, min, 2)?;
                parts.minute = m;
                rest
            }
            Chunk::Second | Chunk::ZeroSecond => {
                let min = if chunk == Chunk::ZeroSecond { 2 } else { 1 };
                let (s, mut rest) = take_digits(value, min, 2)?;
                parts.second = s;
                // fractional seconds are accepted after the seconds
                if !layout.starts_with(['.', ','])
                    && rest.starts_with(['.', ','])
                    && rest[1..].starts_with(|c: char| c.is_ascii_digit())
                {
                    rest = rest[1..].trim_start_matches(|c: char| c.is_ascii_digit());
                }
                rest
            }
            Chunk::LongYear => {
                let (y, rest) = take_digits(value, 4, 4)?;
                parts.year = Some(y);
                rest
            }
            Chunk::Year => {
                let (y, rest) = take_digits(value, 2, 2)?;
                parts.year = Some(if y >= 69 { 1900 + y } else { 2000 + y });
                rest
            }
            Chunk::PmUpper | Chunk::PmLower => {
                let marker = value.get(..2)?;
                parts.pm = Some(match marker.to_ascii_uppercase().as_str() {
                    "PM" => true,
                    "AM" => false,
                    _ => return None,
                });
                &value[2..]
            }
            Chunk::TzAbbrev => {
                let count = value.bytes().take_while(u8::is_ascii_uppercase).count();
                if !(3..=5).contains(&count) {
                    return None;
                }
                &value[count..]
            }
            Chunk::Zone { z } => {
                if z && value.starts_with('Z') {
                    &value[1..]
                } else {
                    let sign = match value.as_bytes().first()? {
                        b'+' => 1,
                        b'-' => -1,
                        _ => return None,
                    };
                    let (hours, rest) = take_digits(&value[1..], 2, 2)?;
                    let rest = rest.strip_prefix(':').unwrap_or(rest);
                    let (minutes, rest) = take_digits(rest, 2, 2).unwrap_or((0, rest));
                    let rest = rest.strip_prefix(':').unwrap_or(rest);
                    let (_, rest) = take_digits(rest, 2, 2).unwrap_or((0, rest));
                    parts.offset = sign * (hours * 3600 + minutes * 60);
                    rest
                }
            }
            Chunk::Fraction => {
                let rest = value.get(1..)?;
                if !value.starts_with(['.', ',']) {
                    return None;
                }
                rest.trim_start_matches(|c: char| c.is_ascii_digit())
            }
        };
    }
    if !value.trim().is_empty() {
        return None;
    }
    if let Some(pm) = parts.pm {
        if !(1..=12).contains(&parts.hour) {
            return None;
        }
        parts.hour = match (pm, parts.hour) {
            (true, 12) => 12,
            (true, h) => h + 12,
            (false, 12) => 0,
            (false, h) => h,
        };
    }
    Some(parts)
}

fn timestamp(parts: Parts, current_year: i64) -> Option<i64> {
    let year = parts.year.filter(|y| *y != 0).unwrap_or(current_year);
    let month = parts.month.unwrap_or(1);
    let day = parts.day.unwrap_or(1);
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || !(0..24).contains(&parts.hour)
        || !(0..60).contains(&parts.minute)
        || !(0..61).contains(&parts.second)
    {
        return None;
    }
    Some(
        days_from_civil(year, month, day) * DAY
            + parts.hour * 3600
            + parts.minute * 60
            + parts.second
            - parts.offset,
    )
}

/// Parses `value` with a Go layout. A missing year is the current one.
pub fn parse_go_layout(value: &str, layout: &str, now: i64) -> Option<i64> {
    timestamp(parse_parts(value.trim(), layout)?, year_of(now))
}

/// Seconds since midnight of a time of day (`15:04`, `3:04 PM`...), 0 when unreadable.
fn time_of_day(text: &str) -> i64 {
    let text = text.trim().to_ascii_uppercase();
    if text.is_empty() {
        return 0;
    }
    for layout in [
        "15:04:05",
        "15:04",
        "3:04 PM",
        "3:04PM",
        "3:04:05 PM",
        "3:04:05PM",
    ] {
        if let Some(parts) = parse_parts(&text, layout)
            && (0..24).contains(&parts.hour)
            && (0..60).contains(&parts.minute)
        {
            return parts.hour * 3600 + parts.minute * 60 + parts.second;
        }
    }
    0
}

/// Parses `2 hours 1 day ago`, `now`...
pub fn from_time_ago(text: &str, now: i64) -> Option<i64> {
    let text = text.to_lowercase();
    if text.contains("now") {
        return Some(now);
    }
    let text = text.replace(',', "").replace("ago", "").replace("and", "");
    let mut seconds = 0.0;
    let mut rest = text.trim();
    while !rest.is_empty() {
        let number_length = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        if number_length == 0 {
            return None;
        }
        let value: f64 = rest[..number_length].parse().ok()?;
        rest = rest[number_length..].trim_start();
        let unit_length = rest
            .find(|c: char| c.is_ascii_digit() || c.is_whitespace() || c == '.')
            .unwrap_or(rest.len());
        let unit = &rest[..unit_length];
        rest = rest[unit_length..].trim_start();
        let factor = if unit.contains("sec") || unit == "s" {
            1.0
        } else if unit.contains("min") || unit == "m" {
            60.0
        } else if unit.contains("hour") || unit.contains("hr") || unit == "h" {
            3600.0
        } else if unit.contains("day") || unit == "d" {
            86_400.0
        } else if unit.contains("week") || unit.contains("wk") || unit == "w" {
            7.0 * 86_400.0
        } else if unit.contains("month") || unit == "mo" {
            30.0 * 86_400.0
        } else if unit.contains("year") || unit == "y" {
            365.0 * 86_400.0
        } else {
            return None;
        };
        seconds += value * factor;
    }
    Some(now - seconds as i64)
}

/// Position of a word (case-insensitive) starting at a word boundary.
fn find_word(text: &str, word: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(position) = lower[from..].find(word) {
        let start = from + position;
        let boundary = start == 0 || !lower.as_bytes()[start - 1].is_ascii_alphanumeric();
        if boundary {
            return Some(start);
        }
        from = start + word.len();
    }
    None
}

/// Removes `word` and the separators that follow it (`today, at 12:30` → `12:30`).
fn after_word(text: &str, start: usize, word: &str) -> String {
    let mut rest = text[start + word.len()..].trim_start_matches([' ', ',']);
    if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("at") {
        rest = rest[2..].trim_start();
    }
    format!("{}{}", &text[..start], rest)
}

/// Go layouts tried by `fuzzytime`.
const FUZZY_LAYOUTS: &[&str] = &[
    "Mon, 02 Jan 2006 15:04:05 -0700",
    "Mon, 02 Jan 2006 15:04:05 MST",
    "2006-01-02T15:04:05Z07:00",
    "2006-01-02T15:04:05.999999999Z07:00",
    "02 Jan 06 15:04 -0700",
    "02 Jan 06 15:04 MST",
    "Mon Jan _2 15:04:05 2006",
    "2006-01-02T15:04:05",
    "2006-01-02T15:04:05.000",
    "2006-01-02 15:04:05",
    "2006-01-02 15:04:05 -0700",
    "2006-01-02 15:04:05 MST",
    "2006-01-02 15:04",
    "2006-01-02",
    "2006-1-2 15:04:05",
    "2006-1-2 15:04",
    "2006-1-2",
    "2006/01/02 15:04:05",
    "2006/01/02 15:04",
    "2006/01/02",
    "2006.01.02 15:04",
    "2006.01.02",
    "Jan 2 2006",
    "Jan 2, 2006",
    "Jan 2 2006 15:04",
    "Jan 2, 2006 15:04",
    "Jan 02 2006",
    "January 2, 2006",
    "January 2 2006",
    "2 Jan 2006",
    "02 Jan 2006",
    "2 Jan 2006 15:04",
    "02 Jan 2006 15:04",
    "02 Jan 2006 15:04:05",
    "2 January 2006",
    "2 January 2006 15:04",
    "02-Jan-2006",
    "2-Jan-2006",
    "02-Jan-06",
    "Mon Jan 2 15:04:05 2006",
    "Mon, 02 Jan 2006",
    "Monday, January 2, 2006",
    "Monday 2 January 2006",
    "Jan 2 15:04",
    "2 Jan 15:04",
];

const US_LAYOUTS: &[&str] = &[
    "01/02/2006 15:04:05",
    "01/02/2006 15:04",
    "01/02/2006",
    "1/2/2006 15:04",
    "1/2/2006",
    "01-02-2006 15:04",
    "01-02-2006",
    "01/02/06",
];

const UK_LAYOUTS: &[&str] = &[
    "02/01/2006 15:04:05",
    "02/01/2006 15:04",
    "02/01/2006",
    "2/1/2006 15:04",
    "2/1/2006",
    "02-01-2006 15:04",
    "02-01-2006",
    "02.01.2006 15:04:05",
    "02.01.2006 15:04",
    "02.01.2006",
    "02/01/06",
];

fn from_fuzzy(text: &str, format: &str, now: i64) -> Option<i64> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (first, second) = if format.eq_ignore_ascii_case("UK") {
        (UK_LAYOUTS, US_LAYOUTS)
    } else {
        (US_LAYOUTS, UK_LAYOUTS)
    };
    FUZZY_LAYOUTS
        .iter()
        .chain(first)
        .chain(second)
        .find_map(|layout| parse_go_layout(&text, layout, now))
}

/// Guesses the date of a text (`DateTimeUtil.FromUnknown`).
pub fn from_unknown(text: &str, format: &str, now: i64) -> Option<i64> {
    let text = text.trim();
    if let Some(t) = parse_go_layout(text, "Mon, 02 Jan 2006 15:04:05 -0700", now) {
        return Some(t);
    }
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().ok();
    }
    let lower = text.to_lowercase();
    if lower.contains("now") {
        return Some(now);
    }
    if find_word(text, "ago").is_some() {
        return from_time_ago(text, now);
    }
    let today = now.div_euclid(DAY) * DAY;
    for (word, shift) in [("today", 0), ("yesterday", -DAY), ("tomorrow", DAY)] {
        if let Some(start) = find_word(text, word) {
            return Some(today + shift + time_of_day(&after_word(text, start, word)));
        }
    }
    for (index, weekday) in WEEKDAYS.iter().enumerate() {
        let word = weekday.to_ascii_lowercase();
        if let Some(start) = find_word(text, &word) {
            let rest = text[start + word.len()..].trim_start();
            if rest.len() >= 2 && rest[..2].eq_ignore_ascii_case("at") {
                let mut day = today + time_of_day(&rest[2..]);
                while (day.div_euclid(DAY) + 4).rem_euclid(7) != index as i64 {
                    day -= DAY;
                }
                return Some(day);
            }
        }
    }
    let year = year_of(now);
    let mut text = text.to_owned();
    // "12-31 10:00" → "<year>-12-31 10:00"
    let bytes = text.as_bytes();
    let first_digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=2).contains(&first_digits) && bytes.get(first_digits) == Some(&b'-') {
        let second_digits = bytes[first_digits + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = first_digits + 1 + second_digits;
        if (1..=2).contains(&second_digits)
            && bytes.get(end).is_none_or(|b| b.is_ascii_whitespace())
        {
            text = format!("{year}-{text}");
        }
    }
    // "12 Dec 10:00" → "12 Dec <year> 10:00"
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() >= 3
        && (1..=2).contains(&tokens[0].len())
        && tokens[0].bytes().all(|b| b.is_ascii_digit())
        && tokens[1].len() == 3
        && tokens[2].contains(':')
        && tokens[2].starts_with(|c: char| c.is_ascii_digit())
    {
        text = format!(
            "{} {} {year} {}",
            tokens[0],
            tokens[1],
            tokens[2..].join(" ")
        );
    }
    from_fuzzy(&text, format, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2024-03-10 15:00:00 UTC, a Sunday
    const NOW: i64 = 1_710_082_800;

    fn at(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
        days_from_civil(y, mo, d) * DAY + h * 3600 + mi * 60 + s
    }

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(at(2024, 3, 10, 15, 0, 0), NOW);
        assert_eq!(format_rfc1123z(NOW), "Sun, 10 Mar 2024 15:00:00 +0000");
        assert_eq!(from_unknown(&format_rfc1123z(NOW), "", NOW), Some(NOW));
    }

    #[test]
    fn go_layouts() {
        assert_eq!(
            parse_go_layout("2024-03-01 12:30", "2006-01-02 15:04", NOW),
            Some(at(2024, 3, 1, 12, 30, 0))
        );
        assert_eq!(
            parse_go_layout("Mar 1, 2024 at 1:05pm", "Jan 2, 2006 at 3:04pm", NOW),
            Some(at(2024, 3, 1, 13, 5, 0))
        );
        assert_eq!(
            parse_go_layout("01/02/23 10:00 +0200", "02/01/06 15:04 -0700", NOW),
            Some(at(2023, 2, 1, 8, 0, 0))
        );
        assert_eq!(
            parse_go_layout("2024-03-01T10:00:00.123Z", "2006-01-02T15:04:05Z07:00", NOW),
            Some(at(2024, 3, 1, 10, 0, 0))
        );
        assert_eq!(
            parse_go_layout("Friday, 1 March", "Monday, 2 January", NOW),
            Some(at(2024, 3, 1, 0, 0, 0))
        );
        assert_eq!(parse_go_layout("2024-02-30", "2006-01-02", NOW), None);
        assert_eq!(parse_go_layout("garbage", "2006-01-02", NOW), None);
    }

    #[test]
    fn relative_and_fuzzy_dates() {
        assert_eq!(from_unknown("2 hours ago", "", NOW), Some(NOW - 7200));
        assert_eq!(
            from_unknown("1 day, 3 hours ago", "", NOW),
            Some(NOW - 97_200)
        );
        assert_eq!(
            from_unknown("Today 12:30", "", NOW),
            Some(at(2024, 3, 10, 12, 30, 0))
        );
        assert_eq!(
            from_unknown("yesterday", "", NOW),
            Some(at(2024, 3, 9, 0, 0, 0))
        );
        assert_eq!(
            from_unknown("Friday at 8:00 PM", "", NOW),
            Some(at(2024, 3, 8, 20, 0, 0))
        );
        assert_eq!(from_unknown("1700000000", "", NOW), Some(1_700_000_000));
        assert_eq!(
            from_unknown("2024-03-01 10:00:00", "", NOW),
            Some(at(2024, 3, 1, 10, 0, 0))
        );
        assert_eq!(
            from_unknown("Mar 1, 2024", "", NOW),
            Some(at(2024, 3, 1, 0, 0, 0))
        );
        assert_eq!(
            from_unknown("01/03/2024", "", NOW),
            Some(at(2024, 1, 3, 0, 0, 0))
        );
        assert_eq!(
            from_unknown("01/03/2024", "UK", NOW),
            Some(at(2024, 3, 1, 0, 0, 0))
        );
        assert_eq!(
            from_unknown("12-31 10:00", "", NOW),
            Some(at(2024, 12, 31, 10, 0, 0))
        );
        assert_eq!(
            from_unknown("12 Dec 10:00", "", NOW),
            Some(at(2024, 12, 12, 10, 0, 0))
        );
        assert_eq!(from_unknown("nonsense", "", NOW), None);
    }
}
