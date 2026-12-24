//! Pure UTC date and time helpers used by the Morrow standard library.
//!
//! Everything here works on milliseconds since the Unix epoch (1970-01-01
//! 00:00:00 UTC) and uses the proleptic Gregorian calendar. There is no time
//! zone database: `parse_iso` accepts explicit numeric offsets and converts
//! them to UTC, and every formatting function emits UTC.

/// Days in a leap cycle, used by the civil calendar algorithms.
const DAYS_PER_ERA: i128 = 146_097;
const MILLIS_PER_SECOND: i128 = 1_000;
const MILLIS_PER_MINUTE: i128 = 60_000;
const MILLIS_PER_HOUR: i128 = 3_600_000;
const MILLIS_PER_DAY: i128 = 86_400_000;

/// True when `year` is a leap year in the proleptic Gregorian calendar.
pub fn is_leap_year(year: i64) -> bool {
    let year = year as i128;
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Number of days in `month` of `year`. Invalid months return `0`.
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Convert days since 1970-01-01 into `(year, month, day)`.
///
/// Uses Howard Hinnant's proleptic Gregorian algorithm, which is exact for
/// the full range of `i64` days.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days as i128 + 719_468;
    let era = if z >= 0 { z } else { z - DAYS_PER_ERA + 1 } / DAYS_PER_ERA;
    let doe = z - era * DAYS_PER_ERA; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    let year = if month <= 2 { y + 1 } else { y };
    (year as i64, month, day)
}

/// Convert a civil date into days since 1970-01-01.
///
/// Returns `None` when the month is not `1..=12`, the day is outside the
/// month, or the result does not fit in `i64`.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let y = year as i128 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let m = month as i128;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + (day as i128 - 1);
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    i64::try_from(days).ok()
}

/// ISO weekday for days since 1970-01-01: `1` is Monday and `7` is Sunday.
///
/// 1970-01-01 was a Thursday, so day zero maps to `4`.
pub fn weekday_from_days(days: i64) -> u32 {
    (((days as i128 + 3).rem_euclid(7)) + 1) as u32
}

fn format_year(year: i64) -> String {
    if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:04}", (year as i128).unsigned_abs())
    } else {
        format!("+{year}")
    }
}

/// Split milliseconds into `(days, milliseconds within the day)` with
/// Euclidean division so negative timestamps stay on the correct day.
fn split_millis(millis: i64) -> (i64, i64) {
    let total = millis as i128;
    let days = total.div_euclid(MILLIS_PER_DAY);
    let in_day = total.rem_euclid(MILLIS_PER_DAY);
    (days as i64, in_day as i64)
}

/// Format milliseconds since the epoch as RFC 3339 UTC text.
///
/// Years `0..=9999` use four digits. Larger years carry a leading `+`, and
/// negative years carry `-` followed by at least four digits.
pub fn format_iso(millis: i64) -> String {
    let (days, in_day) = split_millis(millis);
    let (year, month, day) = civil_from_days(days);
    let hour = in_day / 3_600_000;
    let minute = (in_day % 3_600_000) / 60_000;
    let second = (in_day % 60_000) / 1_000;
    let millisecond = in_day % 1_000;
    format!(
        "{}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millisecond:03}Z",
        format_year(year)
    )
}

fn parse_digits(bytes: &[u8], start: &mut usize, count: usize, label: &str) -> Result<i64, String> {
    if *start + count > bytes.len() {
        return Err(format!("expected {label}"));
    }
    let mut value = 0i64;
    for &byte in &bytes[*start..*start + count] {
        if !byte.is_ascii_digit() {
            return Err(format!("expected {label}"));
        }
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add((byte - b'0') as i64))
            .ok_or_else(|| format!("{label} is out of range"))?;
    }
    *start += count;
    Ok(value)
}

/// Parse ISO 8601 / RFC 3339 text into milliseconds since the Unix epoch.
///
/// Accepted forms:
/// - `YYYY-MM-DD`
/// - `YYYY-MM-DDTHH:MM:SS` (the separator may be `T`, `t` or a space)
/// - an optional fraction of 1 to 9 digits after the seconds (milliseconds
///   use the first three digits; extra digits are truncated)
/// - an optional `Z`/`z` or numeric offset `+HH:MM` / `-HH:MM`
/// - an optional leading `+` or `-` on years wider than four digits or
///   negative years
///
/// Text without an offset is interpreted as UTC.
pub fn parse_iso(text: &str) -> Result<i64, String> {
    if text.is_empty() {
        return Err("empty date text".into());
    }
    if !text.is_ascii() {
        return Err("date text must be ASCII".into());
    }
    let bytes = text.as_bytes();
    let mut pos = 0usize;

    let mut negative_year = false;
    if bytes[pos] == b'-' {
        negative_year = true;
        pos += 1;
    } else if bytes[pos] == b'+' {
        pos += 1;
    }
    let year_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    let year_digits = pos - year_start;
    if year_digits < 4 {
        return Err("expected a four-digit year".into());
    }
    let mut year = 0i64;
    for &byte in &bytes[year_start..pos] {
        year = year
            .checked_mul(10)
            .and_then(|v| v.checked_add((byte - b'0') as i64))
            .ok_or_else(|| "year is out of range".to_string())?;
    }
    if negative_year {
        year = year
            .checked_neg()
            .ok_or_else(|| "year is out of range".to_string())?;
    }
    if pos >= bytes.len() || bytes[pos] != b'-' {
        return Err("expected `-` after the year".into());
    }
    pos += 1;
    let month = parse_digits(bytes, &mut pos, 2, "month")?;
    if pos >= bytes.len() || bytes[pos] != b'-' {
        return Err("expected `-` after the month".into());
    }
    pos += 1;
    let day = parse_digits(bytes, &mut pos, 2, "day")?;
    let month = u32::try_from(month).map_err(|_| "month is out of range".to_string())?;
    let day = u32::try_from(day).map_err(|_| "day is out of range".to_string())?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return Err(format!("invalid date {year:04}-{month:02}-{day:02}"));
    }
    let days =
        days_from_civil(year, month, day).ok_or_else(|| "date is out of range".to_string())?;

    if pos == bytes.len() {
        let millis = days as i128 * MILLIS_PER_DAY;
        return i64::try_from(millis).map_err(|_| "date is out of range".to_string());
    }

    if !matches!(bytes[pos], b'T' | b't' | b' ') {
        return Err("expected `T` between the date and time".into());
    }
    pos += 1;
    let hour = parse_digits(bytes, &mut pos, 2, "hour")?;
    if pos >= bytes.len() || bytes[pos] != b':' {
        return Err("expected `:` after the hour".into());
    }
    pos += 1;
    let minute = parse_digits(bytes, &mut pos, 2, "minute")?;
    if pos >= bytes.len() || bytes[pos] != b':' {
        return Err("expected `:` after the minute".into());
    }
    pos += 1;
    let second = parse_digits(bytes, &mut pos, 2, "second")?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return Err("invalid time of day".into());
    }

    let mut millisecond = 0i64;
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        let fraction_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        let digits = pos - fraction_start;
        if digits == 0 {
            return Err("expected digits after `.`".into());
        }
        if digits > 9 {
            return Err("fraction has more than nine digits".into());
        }
        let mut scale = 100i64;
        for index in 0..3 {
            let digit = if index < digits {
                (bytes[fraction_start + index] - b'0') as i64
            } else {
                0
            };
            millisecond += digit * scale;
            scale /= 10;
        }
    }

    let mut offset_minutes = 0i64;
    if pos < bytes.len() {
        match bytes[pos] {
            b'Z' | b'z' => {
                pos += 1;
            }
            b'+' | b'-' => {
                let sign = if bytes[pos] == b'+' { 1i64 } else { -1i64 };
                pos += 1;
                let offset_hour = parse_digits(bytes, &mut pos, 2, "offset hour")?;
                if pos >= bytes.len() || bytes[pos] != b':' {
                    return Err("expected `:` in the offset".into());
                }
                pos += 1;
                let offset_minute = parse_digits(bytes, &mut pos, 2, "offset minute")?;
                if !(0..=23).contains(&offset_hour) || !(0..=59).contains(&offset_minute) {
                    return Err("invalid UTC offset".into());
                }
                offset_minutes = sign * (offset_hour * 60 + offset_minute);
            }
            _ => return Err("unexpected text after the time".into()),
        }
    }
    if pos != bytes.len() {
        return Err("unexpected text after the time".into());
    }

    let local = days as i128 * MILLIS_PER_DAY
        + hour as i128 * MILLIS_PER_HOUR
        + minute as i128 * MILLIS_PER_MINUTE
        + second as i128 * MILLIS_PER_SECOND
        + millisecond as i128;
    let utc = local - offset_minutes as i128 * MILLIS_PER_MINUTE;
    i64::try_from(utc).map_err(|_| "timestamp is out of range".to_string())
}

/// Format a millisecond duration for people.
///
/// Rules:
/// - Zero is `0ms`; values below one second are `Nms` (for example `500ms`).
/// - Otherwise the largest non-zero unit (days, hours, minutes, seconds) comes
///   first and every smaller unit down to seconds is shown, keeping zero units
///   in the middle (`1d 2h 0m 5s`).
/// - Trailing zero units are left out (`2s`, `1m`, `1h`).
/// - A non-zero millisecond remainder is appended as `Nms` (`1s 500ms`).
/// - Negative durations get a leading `-`.
pub fn format_duration(millis: i64) -> String {
    let negative = millis < 0;
    let total = (millis as i128).abs();
    let sign = if negative { "-" } else { "" };
    if total < MILLIS_PER_SECOND {
        return format!("{sign}{total}ms");
    }
    let days = total / MILLIS_PER_DAY;
    let hours = (total % MILLIS_PER_DAY) / MILLIS_PER_HOUR;
    let minutes = (total % MILLIS_PER_HOUR) / MILLIS_PER_MINUTE;
    let seconds = (total % MILLIS_PER_MINUTE) / MILLIS_PER_SECOND;
    let remainder = total % MILLIS_PER_SECOND;
    let mut parts = vec![
        format!("{}d", days),
        format!("{}h", hours),
        format!("{}m", minutes),
        format!("{}s", seconds),
    ];
    while parts.len() > 1 && parts.first().is_some_and(|part| part.starts_with('0')) {
        parts.remove(0);
    }
    while parts.len() > 1 && parts.last().is_some_and(|part| part.starts_with('0')) {
        parts.pop();
    }
    if remainder > 0 {
        parts.push(format!("{remainder}ms"));
    }
    format!("{sign}{}", parts.join(" "))
}

/// Extract one calendar or clock component from a timestamp.
///
/// `which` is one of `year`, `month`, `day`, `hour`, `minute`, `second`,
/// `millisecond`, `weekday` (ISO: 1 = Monday .. 7 = Sunday) or `dayOfYear`
/// (1-based). Unknown names return `None`.
pub fn part(millis: i64, which: &str) -> Option<i64> {
    let total = millis as i128;
    let total_seconds = total.div_euclid(MILLIS_PER_SECOND);
    let millisecond = total.rem_euclid(MILLIS_PER_SECOND) as i64;
    let days = total_seconds.div_euclid(86_400);
    let seconds_in_day = total_seconds.rem_euclid(86_400);
    match which {
        "year" | "month" | "day" | "dayOfYear" => {
            let (year, month, day) = civil_from_days(days as i64);
            match which {
                "year" => Some(year),
                "month" => Some(month as i64),
                "day" => Some(day as i64),
                _ => {
                    let start = days_from_civil(year, 1, 1)?;
                    Some(days as i64 - start + 1)
                }
            }
        }
        "hour" => Some((seconds_in_day / 3_600) as i64),
        "minute" => Some(((seconds_in_day % 3_600) / 60) as i64),
        "second" => Some((seconds_in_day % 60) as i64),
        "millisecond" => Some(millisecond),
        "weekday" => Some(weekday_from_days(days as i64) as i64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_years() {
        assert!(is_leap_year(2000));
        assert!(is_leap_year(2024));
        assert!(is_leap_year(0));
        assert!(!is_leap_year(1900));
        assert!(!is_leap_year(2100));
        assert!(!is_leap_year(2023));
        assert!(!is_leap_year(-1));
        assert!(is_leap_year(-4));
    }

    #[test]
    fn month_lengths() {
        assert_eq!(days_in_month(2024, 1), 31);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2023, 2), 28);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2024, 4), 30);
        assert_eq!(days_in_month(2024, 12), 31);
        assert_eq!(days_in_month(2024, 0), 0);
        assert_eq!(days_in_month(2024, 13), 0);
    }

    #[test]
    fn civil_conversions_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(days_from_civil(1970, 1, 1), Some(0));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(days_from_civil(2024, 1, 1), Some(19_723));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(days_from_civil(1969, 12, 31), Some(-1));
        assert_eq!(days_from_civil(2024, 2, 29), Some(19_782));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(11016), (2000, 2, 29));
        assert_eq!(civil_from_days(-719_528), (0, 1, 1));
        assert_eq!(days_from_civil(0, 1, 1), Some(-719_528));
    }

    #[test]
    fn civil_conversions_reject_invalid_dates() {
        assert_eq!(days_from_civil(2023, 2, 29), None);
        assert_eq!(days_from_civil(2024, 0, 1), None);
        assert_eq!(days_from_civil(2024, 13, 1), None);
        assert_eq!(days_from_civil(2024, 4, 31), None);
        assert_eq!(days_from_civil(2024, 1, 0), None);
        assert_eq!(days_from_civil(2024, 12, 32), None);
    }

    #[test]
    fn civil_round_trips_over_a_wide_range() {
        let samples = [
            (1969, 7, 20),
            (1970, 1, 1),
            (1999, 12, 31),
            (2000, 2, 29),
            (2024, 2, 29),
            (2026, 12, 23),
            (2100, 3, 1),
            (1900, 3, 1),
            (1, 1, 1),
            (0, 12, 31),
            (9999, 12, 31),
            (10000, 1, 1),
            (-1, 1, 1),
            (-400, 2, 29),
        ];
        for (year, month, day) in samples {
            let days = days_from_civil(year, month, day).expect("valid sample date");
            assert_eq!(
                civil_from_days(days),
                (year, month, day),
                "round trip for {year:04}-{month:02}-{day:02}"
            );
        }
        for days in [-1_000_000i64, -1, 0, 1, 500_000, 3_000_000, 100_000_000] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), Some(days));
        }
    }

    #[test]
    fn weekdays() {
        assert_eq!(weekday_from_days(0), 4); // Thursday
        assert_eq!(weekday_from_days(1), 5);
        assert_eq!(weekday_from_days(4), 1); // Monday 1970-01-05
        assert_eq!(weekday_from_days(-1), 3); // Wednesday
        let y2k = days_from_civil(2000, 1, 1).unwrap();
        assert_eq!(weekday_from_days(y2k), 6); // Saturday
        let leap_day = days_from_civil(2024, 2, 29).unwrap();
        assert_eq!(weekday_from_days(leap_day), 4); // Thursday
    }

    #[test]
    fn format_iso_known_values() {
        assert_eq!(format_iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_iso(1), "1970-01-01T00:00:00.001Z");
        assert_eq!(format_iso(86_399_999), "1970-01-01T23:59:59.999Z");
        assert_eq!(format_iso(86_400_000), "1970-01-02T00:00:00.000Z");
        assert_eq!(format_iso(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(format_iso(-1_001), "1969-12-31T23:59:58.999Z");
        assert_eq!(format_iso(-86_400_000), "1969-12-31T00:00:00.000Z");
        assert_eq!(format_iso(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(format_iso(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(format_iso(i64::MAX), "+292278994-08-17T07:12:55.807Z");
        assert_eq!(format_iso(i64::MIN), "-292275055-05-16T16:47:04.192Z");
    }

    #[test]
    fn negative_timestamps_use_euclidean_division() {
        for millis in [-1i64, -999, -1_000, -1_001, -86_400_001, -123_456_789_012] {
            let text = format_iso(millis);
            assert_eq!(parse_iso(&text).unwrap(), millis, "round trip {millis}");
        }
    }

    #[test]
    fn parse_iso_basic_forms() {
        assert_eq!(parse_iso("1970-01-01"), Ok(0));
        assert_eq!(parse_iso("1970-01-01T00:00:00").unwrap(), 0);
        assert_eq!(parse_iso("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(parse_iso("1970-01-01t00:00:00z").unwrap(), 0);
        assert_eq!(parse_iso("1970-01-01 00:00:00").unwrap(), 0);
        assert_eq!(parse_iso("1970-01-02").unwrap(), 86_400_000);
        assert_eq!(
            parse_iso("2023-11-14T22:13:20.123Z").unwrap(),
            1_700_000_000_123
        );
        assert_eq!(parse_iso("2000-02-29T00:00:00Z").unwrap(), 951_782_400_000);
        assert_eq!(parse_iso("1969-12-31T23:59:59.999Z").unwrap(), -1);
        assert_eq!(
            parse_iso("+292278994-08-17T07:12:55.807Z").unwrap(),
            i64::MAX
        );
    }

    #[test]
    fn parse_iso_offsets_normalize_to_utc() {
        assert_eq!(
            parse_iso("2024-01-01T02:00:00+02:00").unwrap(),
            parse_iso("2024-01-01T00:00:00Z").unwrap()
        );
        assert_eq!(
            parse_iso("2023-12-31T19:00:00-05:00").unwrap(),
            parse_iso("2024-01-01T00:00:00Z").unwrap()
        );
        assert_eq!(
            parse_iso("2024-01-01T00:30:00+00:30").unwrap(),
            parse_iso("2024-01-01T00:00:00Z").unwrap()
        );
        assert_eq!(
            parse_iso("2023-12-31T23:30:00-00:30").unwrap(),
            parse_iso("2024-01-01T00:00:00Z").unwrap()
        );
        assert_eq!(
            parse_iso("2024-01-01T05:45:00.5+05:45").unwrap(),
            parse_iso("2024-01-01T00:00:00.500Z").unwrap()
        );
    }

    #[test]
    fn parse_iso_fractions() {
        assert_eq!(parse_iso("1970-01-01T00:00:00.5Z").unwrap(), 500);
        assert_eq!(parse_iso("1970-01-01T00:00:00.05Z").unwrap(), 50);
        assert_eq!(parse_iso("1970-01-01T00:00:00.005Z").unwrap(), 5);
        assert_eq!(parse_iso("1970-01-01T00:00:00.123456789Z").unwrap(), 123);
        assert_eq!(
            parse_iso("1970-01-01T00:00:00.1239Z").unwrap(),
            123,
            "digits after milliseconds are truncated"
        );
    }

    #[test]
    fn parse_iso_round_trips_formatted_values() {
        let samples = [
            0i64,
            1,
            -1,
            1_700_000_000_123,
            -1_700_000_000_123,
            951_782_400_000,
            -2_208_988_800_000,
            253_402_300_799_000,
            i64::MAX,
            i64::MIN,
        ];
        for millis in samples {
            let text = format_iso(millis);
            assert_eq!(parse_iso(&text).unwrap(), millis, "round trip {text}");
        }
    }

    #[test]
    fn parse_iso_rejects_invalid_text() {
        let bad = [
            "",
            "2024-01-01T",
            "2024-1-01",
            "2024-01-1",
            "24-01-01",
            "2024-13-01",
            "2024-00-01",
            "2024-01-00",
            "2023-02-29T00:00:00Z",
            "2024-04-31T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2024-01-01T23:60:00Z",
            "2024-01-01T23:59:60Z",
            "2024-01-01T00:00:00.X",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00.1234567890Z",
            "2024-01-01T00:00:00+2:00",
            "2024-01-01T00:00:00+24:00",
            "2024-01-01T00:00:00Zjunk",
            "2024-01-01T00:00:00z ",
            "2024-01-01 12:00",
            "2024-01-01X00:00:00Z",
            "abcd-01-01",
            "2024-01-01T00:00:00+02",
            "+-2024-01-01",
            "2024-01-01T00:00:00,5Z",
            "2024-01-01T00:00:00Z+02:00",
        ];
        for text in bad {
            assert!(parse_iso(text).is_err(), "expected error for `{text}`");
        }
    }

    #[test]
    fn parse_iso_expanded_years() {
        let negative = parse_iso("-0001-01-01T00:00:00Z").unwrap();
        assert_eq!(part(negative, "year"), Some(-1));
        assert_eq!(format_iso(negative), "-0001-01-01T00:00:00.000Z");
        let far = parse_iso("+10000-01-01T00:00:00Z").unwrap();
        assert_eq!(part(far, "year"), Some(10000));
        assert_eq!(format_iso(far), "+10000-01-01T00:00:00.000Z");
    }

    #[test]
    fn format_duration_rules() {
        assert_eq!(format_duration(0), "0ms");
        assert_eq!(format_duration(1), "1ms");
        assert_eq!(format_duration(500), "500ms");
        assert_eq!(format_duration(999), "999ms");
        assert_eq!(format_duration(1_000), "1s");
        assert_eq!(format_duration(1_500), "1s 500ms");
        assert_eq!(format_duration(2_000), "2s");
        assert_eq!(format_duration(60_000), "1m");
        assert_eq!(format_duration(65_000), "1m 5s");
        assert_eq!(format_duration(3_600_000), "1h");
        assert_eq!(format_duration(3_604_000), "1h 0m 4s");
        assert_eq!(format_duration(3_605_000), "1h 0m 5s");
        assert_eq!(format_duration(7_383_000), "2h 3m 3s");
        assert_eq!(format_duration(90_061_005), "1d 1h 1m 1s 5ms");
        assert_eq!(
            format_duration(86_400_000 + 7_200_000 + 5_000),
            "1d 2h 0m 5s"
        );
        assert_eq!(format_duration(-500), "-500ms");
        assert_eq!(format_duration(-1_500), "-1s 500ms");
        assert_eq!(format_duration(-86_400_000), "-1d");
        assert_eq!(format_duration(i64::MIN), "-106751991167d 7h 12m 55s 808ms");
    }

    #[test]
    fn parts_of_a_timestamp() {
        let millis = parse_iso("2024-03-05T06:07:08.009Z").unwrap();
        assert_eq!(part(millis, "year"), Some(2024));
        assert_eq!(part(millis, "month"), Some(3));
        assert_eq!(part(millis, "day"), Some(5));
        assert_eq!(part(millis, "hour"), Some(6));
        assert_eq!(part(millis, "minute"), Some(7));
        assert_eq!(part(millis, "second"), Some(8));
        assert_eq!(part(millis, "millisecond"), Some(9));
        assert_eq!(part(millis, "weekday"), Some(2)); // Tuesday
        assert_eq!(part(millis, "dayOfYear"), Some(65)); // 31 + 29 + 5
        assert_eq!(part(millis, "nope"), None);
    }

    #[test]
    fn parts_handle_negative_timestamps_and_boundaries() {
        assert_eq!(part(-1, "year"), Some(1969));
        assert_eq!(part(-1, "month"), Some(12));
        assert_eq!(part(-1, "day"), Some(31));
        assert_eq!(part(-1, "hour"), Some(23));
        assert_eq!(part(-1, "minute"), Some(59));
        assert_eq!(part(-1, "second"), Some(59));
        assert_eq!(part(-1, "millisecond"), Some(999));
        assert_eq!(part(-1, "weekday"), Some(3));
        assert_eq!(part(-1, "dayOfYear"), Some(365));
        let leap = parse_iso("2024-12-31T23:59:59Z").unwrap();
        assert_eq!(part(leap, "dayOfYear"), Some(366));
        let new_year = parse_iso("2025-01-01").unwrap();
        assert_eq!(part(new_year, "dayOfYear"), Some(1));
        // Extreme values must not panic.
        for value in [i64::MIN, i64::MAX] {
            assert!(part(value, "year").is_some());
            assert!(part(value, "weekday").is_some());
            assert!(part(value, "dayOfYear").is_some());
            assert!(format_duration(value).starts_with('-') || value >= 0);
        }
    }
}
