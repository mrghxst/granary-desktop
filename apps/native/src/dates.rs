//! Calendar dates without a date crate: ISO strings from the server, today's date, ages and "how long ago".
/// "1970-03-12" (or a longer ISO time) → (1970, 3, 12).
pub fn civil(date: &str) -> Option<(i32, i32, i32)> {
    let mut parts = date.get(..10)?.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Today's date (UTC) from the system clock.
pub fn today() -> (i32, i32, i32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    civil_from_days((secs / 86_400) as i64)
}

/// Days since 1970-01-01 → (year, month, day) (H. Hinnant's civil_from_days).
pub fn civil_from_days(z: i64) -> (i32, i32, i32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as i32, m as i32, d as i32)
}

/// Whole years from `birth` to `death` (or `now`); None for dates that make no sense (as the web app).
pub fn age(birth: &str, death: Option<&str>, now: (i32, i32, i32)) -> Option<i32> {
    let (by, bm, bd) = civil(birth)?;
    let (ey, em, ed) = match death {
        Some(d) => civil(d)?,
        None => now,
    };
    let years = ey - by - i32::from((em, ed) < (bm, bd));
    (0..130).contains(&years).then_some(years)
}

/// Days since 1970-01-01 of a calendar date (H. Hinnant's days_from_civil).
pub fn days_from_civil(y: i32, m: i32, d: i32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Seconds since 1970 of an RFC 3339 time ("2026-12-13T14:03:26.5Z", "…+01:00").
pub fn unix_seconds(t: &str) -> Option<i64> {
    let (y, m, d) = civil(t)?;
    let time = t.get(11..19)?;
    let mut hms = time.split(':').map(|x| x.parse::<i64>().ok());
    let (h, mi, s) = (hms.next()??, hms.next()??, hms.next()??);
    let rest = t
        .get(19..)?
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match rest {
        "" | "Z" | "z" => 0,
        o => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let oh: i64 = o.get(1..3)?.parse().ok()?;
            let om: i64 = o.get(4..6)?.parse().ok()?;
            sign * (oh * 3600 + om * 60)
        }
    };
    Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + s - offset)
}

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// How long ago, as the web app words it: minutes, hours, days, then the date itself after a week.
#[derive(Debug, PartialEq, Eq)]
pub enum Ago {
    Now,
    Minutes(i32),
    Hours(i32),
    Days(i32),
    Date(i32, i32, i32),
}

pub fn ago(t: &str, now: i64) -> Option<Ago> {
    let secs = (now - unix_seconds(t)?).max(0);
    let minutes = (secs as f64 / 60.0).round() as i64;
    let hours = (minutes as f64 / 60.0).round() as i64;
    let days = (hours as f64 / 24.0).round() as i64;
    Some(if minutes < 1 {
        Ago::Now
    } else if minutes < 60 {
        Ago::Minutes(minutes as i32)
    } else if hours < 24 {
        Ago::Hours(hours as i32)
    } else if days < 7 {
        Ago::Days(days as i32)
    } else {
        let (y, m, d) = civil(t)?;
        Ago::Date(y, m, d)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_and_read_like_the_web_app() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        assert_eq!(days_from_civil(2024, 10, 4), 20_000);
        assert_eq!(days_from_civil(2000, 2, 29), 11_016);
        assert_eq!(civil("1970-03-12T00:00:00Z"), Some((1970, 3, 12)));
        assert_eq!(civil("not a date"), None);
        assert_eq!(age("1970-03-12", None, (2026, 3, 11)), Some(55));
        assert_eq!(age("1970-03-12", None, (2026, 3, 12)), Some(56));
        assert_eq!(age("1900-01-01", Some("1950-06-01"), (2026, 1, 1)), Some(50));
        assert_eq!(age("1800-01-01", None, (2026, 1, 1)), None);
        assert_eq!(unix_seconds("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(unix_seconds("1970-01-02T01:00:00.123+01:00"), Some(86_400));
        assert_eq!(unix_seconds("1970-01-01T00:00:00-00:30"), Some(1800));
        let t = 1_000_000_000;
        let iso = "2001-09-09T01:46:40Z";
        assert_eq!(unix_seconds(iso), Some(t));
        assert_eq!(ago(iso, t + 20), Some(Ago::Now));
        assert_eq!(ago(iso, t + 300), Some(Ago::Minutes(5)));
        assert_eq!(ago(iso, t + 3 * 3600), Some(Ago::Hours(3)));
        assert_eq!(ago(iso, t + 2 * 86_400), Some(Ago::Days(2)));
        assert_eq!(ago(iso, t + 30 * 86_400), Some(Ago::Date(2001, 9, 9)));
    }
}
