//! Release date parsing.
//!
//! The Steam Store returns localized, free-form dates ("12 mars 2020", "Mar 12, 2020",
//! "T1 2026", "Coming soon"…). They are converted to a sortable ISO form:
//! `YYYY-MM-DD` when the day is known, `YYYY-MM` or `YYYY` otherwise.

const MONTHS: [&[&str]; 12] = [
    &["january", "jan", "janvier", "janv"],
    &["february", "feb", "fevrier", "fevr", "fev"],
    &["march", "mar", "mars"],
    &["april", "apr", "avril", "avr"],
    &["may", "mai"],
    &["june", "jun", "juin"],
    &["july", "jul", "juillet", "juil"],
    &["august", "aug", "aout"],
    &["september", "sep", "sept", "septembre"],
    &["october", "oct", "octobre"],
    &["november", "nov", "novembre"],
    &["december", "dec", "decembre"],
];

fn normalize(token: &str) -> String {
    token
        .trim_matches(|c: char| c == '.' || c == ',')
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'É' => 'e',
            'û' | 'ù' => 'u',
            'ô' => 'o',
            'à' | 'â' => 'a',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

fn month_number(token: &str) -> Option<u32> {
    let token = normalize(token);
    MONTHS
        .iter()
        .position(|names| names.contains(&token.as_str()))
        .and_then(|index| u32::try_from(index + 1).ok())
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
    }
}

/// Converts a release date label to a sortable ISO form, or `None` if no year is found.
pub fn parse_release_date(label: &str) -> Option<String> {
    let tokens: Vec<&str> = label
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .collect();

    let mut year: Option<i32> = None;
    let mut month: Option<u32> = None;
    let mut day: Option<u32> = None;

    for token in &tokens {
        let clean = token.trim_matches(|c: char| c == '.' || c == ',');
        if let Ok(number) = clean.parse::<u32>() {
            if (1900..=2200).contains(&number) && clean.len() == 4 {
                year = i32::try_from(number).ok();
            } else if (1..=31).contains(&number) && day.is_none() {
                day = Some(number);
            }
        } else if let Some(m) = month_number(clean) {
            month = Some(m);
        } else if let Some(iso) = parse_iso(clean) {
            return Some(iso);
        }
    }

    let year = year?;
    match (month, day) {
        (Some(month), Some(day)) if day <= days_in_month(year, month) => {
            Some(format!("{year:04}-{month:02}-{day:02}"))
        }
        (Some(month), _) => Some(format!("{year:04}-{month:02}")),
        _ => Some(format!("{year:04}")),
    }
}

/// Accepts an already ISO formatted date (`2020-03-12`).
fn parse_iso(value: &str) -> Option<String> {
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Converts a Unix timestamp (seconds) to an ISO date (UTC).
pub fn unix_to_iso_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (
        year,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_dates() {
        assert_eq!(
            parse_release_date("12 mars 2020").as_deref(),
            Some("2020-03-12")
        );
        assert_eq!(
            parse_release_date("1 févr. 2021").as_deref(),
            Some("2021-02-01")
        );
        assert_eq!(
            parse_release_date("25 déc. 2019").as_deref(),
            Some("2019-12-25")
        );
        assert_eq!(
            parse_release_date("3 août 2023").as_deref(),
            Some("2023-08-03")
        );
        assert_eq!(parse_release_date("juil. 2024").as_deref(), Some("2024-07"));
        assert_eq!(parse_release_date("T1 2026").as_deref(), Some("2026"));
    }

    #[test]
    fn english_dates() {
        assert_eq!(
            parse_release_date("Mar 12, 2020").as_deref(),
            Some("2020-03-12")
        );
        assert_eq!(
            parse_release_date("12 Mar, 2020").as_deref(),
            Some("2020-03-12")
        );
        assert_eq!(
            parse_release_date("September 2025").as_deref(),
            Some("2025-09")
        );
        assert_eq!(parse_release_date("Q3 2026").as_deref(), Some("2026"));
        assert_eq!(parse_release_date("2027").as_deref(), Some("2027"));
    }

    #[test]
    fn unknown_dates() {
        assert_eq!(parse_release_date("Coming soon"), None);
        assert_eq!(parse_release_date("À annoncer"), None);
        assert_eq!(parse_release_date(""), None);
    }

    #[test]
    fn invalid_days_fall_back_to_month() {
        assert_eq!(
            parse_release_date("31 févr. 2021").as_deref(),
            Some("2021-02")
        );
        assert_eq!(
            parse_release_date("29 Feb, 2024").as_deref(),
            Some("2024-02-29")
        );
    }

    #[test]
    fn iso_dates_are_kept() {
        assert_eq!(
            parse_release_date("2020-03-12").as_deref(),
            Some("2020-03-12")
        );
    }

    #[test]
    fn unix_timestamps() {
        assert_eq!(unix_to_iso_date(0), "1970-01-01");
        assert_eq!(unix_to_iso_date(1_583_971_200), "2020-03-12");
        assert_eq!(unix_to_iso_date(951_782_400), "2000-02-29");
        assert_eq!(unix_to_iso_date(-86_400), "1969-12-31");
    }
}
