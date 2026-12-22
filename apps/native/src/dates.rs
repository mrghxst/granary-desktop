//! Calendar dates without a date crate: ISO strings from the server, today's date, ages and "how long ago".
/// "1970-03-12" (or a longer ISO time) → (1970, 3, 12).
pub fn civil(date: &str) -> Option<(i32, i32, i32)> {
    let mut parts = date.get(..10)?.split('-');
    let y = parts.next()?.parse().ok()?;
    let m = parts.next()?.parse().ok()?;
    let d = parts.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// The date of an instant ("2026-12-01T23:30:00Z") on the viewer's clock.
pub fn local_civil(t: &str) -> Option<(i32, i32, i32)> {
    let s = unix_seconds(t)?;
    Some(civil_from_days((s + local_offset(s)).div_euclid(86_400)))
}

/// Today's date on the viewer's clock.
pub fn today() -> (i32, i32, i32) {
    let now = now_seconds();
    civil_from_days((now + local_offset(now)).div_euclid(86_400))
}

/// Seconds the viewer's clock is ahead of UTC at instant `t` (daylight saving included); 0 when unknown.
#[cfg(windows)]
pub fn local_offset(t: i64) -> i64 {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let days = t.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let s = t.rem_euclid(86_400);
    let utc = SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        wDay: d as u16,
        wHour: (s / 3600) as u16,
        wMinute: (s / 60 % 60) as u16,
        wSecond: (s % 60) as u16,
        ..Default::default()
    };
    let mut local = SYSTEMTIME::default();
    // SAFETY: both pointers are to live SYSTEMTIME values; a null zone means the current one.
    if unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.is_err() {
        return 0;
    }
    let l = days_from_civil(local.wYear.into(), local.wMonth.into(), local.wDay.into()) * 86_400
        + i64::from(local.wHour) * 3600
        + i64::from(local.wMinute) * 60
        + i64::from(local.wSecond);
    l - t
}

#[cfg(not(windows))]
pub fn local_offset(_t: i64) -> i64 {
    0
}

/// The viewer's IANA time zone ("Europe/Zurich"), for the server to group a calendar into local days.
#[cfg(windows)]
pub fn zone() -> Option<String> {
    let z = windows::Globalization::Calendar::new()
        .ok()?
        .GetTimeZone()
        .ok()?
        .to_string();
    (!z.is_empty()).then_some(z)
}

#[cfg(not(windows))]
pub fn zone() -> Option<String> {
    None
}

/// The Monday of the week holding day number `days` (days since 1970-01-01, a Thursday).
pub fn monday(days: i64) -> i64 {
    days - (days + 3).rem_euclid(7)
}

/// "2026-12-14" for a day number.
pub fn iso(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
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

pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// RFC 3339 UTC with milliseconds ("2026-12-13T14:03:26.512Z") for milliseconds since 1970.
pub fn iso_ms(ms: i64) -> String {
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}Z",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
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
        let (y, m, d) = local_civil(t)?;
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
        // 2026-12-14 is a Monday; the Thursday and Sunday after it share its week.
        let mon = days_from_civil(2026, 12, 14);
        assert_eq!(monday(mon), mon);
        assert_eq!(monday(mon + 3), mon);
        assert_eq!(monday(mon + 6), mon);
        assert_eq!(monday(mon + 7), mon + 7);
        assert_eq!(iso(mon), "2026-12-14");
        assert_eq!(unix_seconds("1970-01-02T01:00:00.123+01:00"), Some(86_400));
        assert_eq!(unix_seconds("1970-01-01T00:00:00-00:30"), Some(1800));
        let t = 1_000_000_000;
        let iso = "2001-09-09T01:46:40Z";
        assert_eq!(unix_seconds(iso), Some(t));
        assert_eq!(ago(iso, t + 20), Some(Ago::Now));
        assert_eq!(ago(iso, t + 300), Some(Ago::Minutes(5)));
        assert_eq!(ago(iso, t + 3 * 3600), Some(Ago::Hours(3)));
        assert_eq!(ago(iso, t + 2 * 86_400), Some(Ago::Days(2)));
        // The day is the one here, whichever time zone the test runs in.
        assert_eq!(
            ago(iso, t + 30 * 86_400),
            local_civil(iso).map(|(y, m, d)| Ago::Date(y, m, d))
        );
    }
}
