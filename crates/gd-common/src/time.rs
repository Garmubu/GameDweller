//! Time helpers. Persisted timestamps are Unix epoch milliseconds.

use std::time::{SystemTime, UNIX_EPOCH};

/// Current time as Unix epoch milliseconds.
pub fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Current time as Unix epoch seconds, for the formats that count in seconds.
pub fn now_secs() -> i64 {
    now_ms() / 1000
}

/// Number of days of a month (proleptic Gregorian calendar).
pub fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian calendar).
///
/// Howard Hinnant's `days_from_civil` algorithm.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Unix epoch milliseconds of a civil date and time (no time zone applied).
pub fn civil_ms(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    ((days_from_civil(year, month, day) * 24 + hour) * 60 + minute) * 60_000 + second * 1000
}

/// Milliseconds of a Windows `SYSTEMTIME` as if it were UTC.
#[cfg(windows)]
pub(crate) fn system_time_ms(time: &windows::Win32::Foundation::SYSTEMTIME) -> i64 {
    civil_ms(
        i64::from(time.wYear),
        i64::from(time.wMonth),
        i64::from(time.wDay),
        i64::from(time.wHour),
        i64::from(time.wMinute),
        i64::from(time.wSecond),
    ) + i64::from(time.wMilliseconds)
}

/// Civil date (year, month, day) of a day number since 1970-01-01.
///
/// Howard Hinnant's `civil_from_days` algorithm.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_is_after_2024() {
        // 2024-01-01T00:00:00Z
        assert!(now_ms() > 1_704_067_200_000);
    }

    #[test]
    fn months_have_their_length() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(now_secs(), now_ms() / 1000);
    }

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(
            civil_from_days(days_from_civil(1999, 12, 31)),
            (1999, 12, 31)
        );
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 2024-01-01T00:00:00Z, then 2026-12-05 10:00:51.
        assert_eq!(civil_ms(2024, 1, 1, 0, 0, 0), 1_704_067_200_000);
        assert_eq!(
            civil_ms(2026, 12, 5, 10, 0, 51) - civil_ms(2026, 12, 5, 0, 0, 0),
            36_051_000
        );
    }
}
