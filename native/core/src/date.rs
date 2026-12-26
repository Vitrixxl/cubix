//! Dates as the API writes them (ISO 8601, UTC) and as the interface shows them (the device's time zone).
use chrono::{DateTime, Datelike, Local, TimeZone, Utc};

/// Milliseconds since 1970 from an ISO date ("2026-11-22T10:04:05.123Z"; SQLite's "2026-11-22 10:04:05" too).
pub fn parse(s: &str) -> Option<i64> {
    if let Some(ms) = written(s.as_bytes()) { return Some(ms) }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) { return Some(d.timestamp_millis()) }
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").ok().map(|d| d.and_utc().timestamp_millis())
}

/// A date as `iso` writes it, the one every solve has: read by hand, ten times as fast as in general.
fn written(b: &[u8]) -> Option<i64> {
    if b.len() != 24 || (b[4], b[7], b[10], b[13], b[16], b[19], b[23]) != (b'-', b'-', b'T', b':', b':', b'.', b'Z') { return None }
    let number = |at: std::ops::Range<usize>| b[at].iter().try_fold(0i64, |n, c| c.is_ascii_digit().then(|| n * 10 + (c - b'0') as i64));
    let (y, m, d, h, min, sec, ms) = (number(0..4)?, number(5..7)?, number(8..10)?, number(11..13)?, number(14..16)?, number(17..19)?, number(20..23)?);
    // A day no month has, a leap second: chrono's to judge.
    if !(1..=12).contains(&m) || !(1..=28).contains(&d) && chrono::NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32).is_none() || h > 23 || min > 59 || sec > 59 { return None }
    // Days from the civil date, the year beginning in March (Howard Hinnant's).
    let y = if m <= 2 { y - 1 } else { y };
    let (era, of) = (y.div_euclid(400), y.rem_euclid(400));
    let day = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + of * 365 + of / 4 - of / 100 + day - 719_468;
    Some((((days * 24 + h) * 60 + min) * 60 + sec) * 1000 + ms)
}

pub fn iso(ms: i64) -> String { digits(ms).map_or_else(|| Utc.timestamp_millis_opt(ms).single().unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true), |b| String::from_utf8_lossy(&b).into_owned()) }

/// `iso` for the years written with four digits, by hand as `written` reads them.
fn digits(ms: i64) -> Option<[u8; 24]> {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let (era, of) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let day = of - (365 * year + year / 4 - year / 100);
    let mp = (5 * day + 2) / 153;
    let (d, m) = (day - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = year + era * 400 + (m <= 2) as i64;
    if !(0..=9999).contains(&y) { return None }
    let mut out = *b"0000-00-00T00:00:00.000Z";
    for (end, mut n) in [(4, y), (7, m), (10, d), (13, rest / 3_600_000), (16, rest / 60_000 % 60), (19, rest / 1000 % 60), (23, rest % 1000)] {
        let mut i = end;
        while n > 0 {
            i -= 1;
            out[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }
    Some(out)
}

/// A moment of a row (ms since 1970), written as the API writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp(pub i64);

impl Stamp {
    pub fn now() -> Self { Stamp(crate::store::now_ms() as i64) }
}
impl std::fmt::Display for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&iso(self.0)) }
}
impl serde::Serialize for Stamp {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match digits(self.0) { Some(b) => s.serialize_str(std::str::from_utf8(&b).unwrap_or_default()), None => s.serialize_str(&iso(self.0)) }
    }
}
impl<'de> serde::Deserialize<'de> for Stamp {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Stamp;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("a date") }
            fn visit_str<E>(self, s: &str) -> Result<Stamp, E> { Ok(Stamp(parse(s).unwrap_or(0))) }
        }
        d.deserialize_str(V)
    }
}

fn local(ms: i64) -> DateTime<Local> { Local.timestamp_millis_opt(ms).single().unwrap_or_default() }

/// The local day of a moment, as days since 1970 (for streaks and activity).
pub fn day(ms: i64) -> i64 { local(ms).date_naive().num_days_from_ce() as i64 }

pub fn today() -> i64 { day(crate::store::now_ms() as i64) }

/// The local midnight a day begins at (or an hour or two later, where clocks are put forward at midnight).
pub fn day_start(day: i64) -> i64 {
    let d = chrono::NaiveDate::from_num_days_from_ce_opt(day as i32).unwrap_or_default();
    (0..3).find_map(|h| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0)?).earliest()).map_or(0, |t| t.timestamp_millis())
}

/// The days of moments that follow one another: the time zone is asked once a day, not once a moment.
#[derive(Default)]
pub struct Days {
    from: i64,
    to: i64,
    day: i64,
}

impl Days {
    pub fn of(&mut self, ms: i64) -> i64 {
        if !(self.from..self.to).contains(&ms) {
            self.day = day(ms);
            (self.from, self.to) = (day_start(self.day), day_start(self.day + 1));
        }
        self.day
    }
    /// The hour of the day of a moment of the day last asked for (`of`).
    pub fn hour(&self, ms: i64) -> usize { ((ms - self.from) / 3_600_000).clamp(0, 23) as usize }
}

/// The month a day is in, as `month` counts them.
pub fn month_of(day: i64) -> i64 { chrono::NaiveDate::from_num_days_from_ce_opt(day as i32).map_or(0, |d| d.year() as i64 * 12 + d.month0() as i64) }

/// The days of a month, counted as `month_of` does.
pub fn days_of(month: i64) -> std::ops::Range<i64> {
    let first = |m: i64| chrono::NaiveDate::from_ymd_opt(m.div_euclid(12) as i32, m.rem_euclid(12) as u32 + 1, 1).map_or(0, |d| d.num_days_from_ce() as i64);
    first(month)..first(month + 1)
}

/// "22 Nov", or "22 Nov 2025" in another year.
pub fn short(ms: i64) -> String {
    let d = local(ms);
    let month = crate::i18n::t(MONTHS[d.month0() as usize]);
    if d.year() == local(crate::store::now_ms() as i64).year() { format!("{} {}", d.day(), month) } else { format!("{} {} {}", d.day(), month, d.year()) }
}

/// A day as the server names it ("2026-11-22"), as `short` writes it.
pub fn short_of(day: &str) -> String { chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_or_else(|_| day.into(), |d| short(day_start(d.num_days_from_ce() as i64))) }

/// A local day (as `day` counts them), as `short` writes it, its weekday first: "Mon 22 Nov".
pub fn of_day(day: i64) -> String {
    let Some(d) = chrono::NaiveDate::from_num_days_from_ce_opt(day as i32) else { return String::new() };
    let month = crate::i18n::t(MONTHS[d.month0() as usize]);
    let weekday = crate::i18n::t(WEEKDAYS[d.weekday().num_days_from_monday() as usize]);
    if d.year() == local(crate::store::now_ms() as i64).year() { format!("{weekday} {} {month}", d.day()) } else { format!("{weekday} {} {month} {}", d.day(), d.year()) }
}

/// The name of a month, 0 for January: "Jan".
pub fn month_name(month: usize) -> String { crate::i18n::t(MONTHS[month % 12]) }

/// The local month of a moment, counted from year 0, and its name: "Nov".
pub fn month(ms: i64) -> (i64, String) {
    let d = local(ms);
    (d.year() as i64 * 12 + d.month0() as i64, crate::i18n::t(MONTHS[d.month0() as usize]))
}

/// "22 Nov, 14:05".
pub fn with_time(ms: i64) -> String { format!("{}, {}", short(ms), local(ms).format("%H:%M")) }

/// "just now", "5 min ago", "3 h ago", or the day.
pub fn ago(ms: i64) -> String {
    let gone = (crate::store::now_ms() as i64 - ms) / 1000;
    if gone < 60 { crate::i18n::t("just now") } else if gone < 3600 { crate::i18n::tf("{0} min ago", &[&(gone / 60)]) } else if gone < 86_400 { crate::i18n::tf("{0} h ago", &[&(gone / 3600)]) } else { short(ms) }
}

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[cfg(test)]
mod tests {
    #[test]
    fn reads_what_it_writes() {
        let ms = 1_790_000_000_123;
        assert_eq!(super::parse(&super::iso(ms)), Some(ms));
        assert_eq!(super::parse("2026-11-22 10:04:05"), Some(1_795_341_845_000));
        assert_eq!(super::parse("2026-11-22 10:04:05.250"), Some(1_795_341_845_250));
        assert_eq!(super::parse("2026-11-22T12:04:05.000+02:00"), Some(1_795_341_845_000));
        for wrong in ["", "yesterday", "2026-02-30T10:04:05.000Z", "2026-13-01T10:04:05.000Z", "2026-11-22T10:04:0x.000Z"] { assert_eq!(super::parse(wrong), None, "{wrong}") }
    }

    /// By hand or by chrono, the same dates, on both sides of 1970 and of the leap years.
    #[test]
    fn writes_as_chrono_does() {
        use chrono::TimeZone;
        let mut ms = -70_000_000_000_000i64;
        while ms < 260_000_000_000_000 {
            let chrono = chrono::Utc.timestamp_millis_opt(ms).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            if chrono.len() == 24 {
                assert_eq!(super::iso(ms), chrono);
                assert_eq!(super::written(chrono.as_bytes()), Some(ms), "{chrono}");
            }
            ms += 40_703_999_917;
        }
    }

    #[test]
    fn days_that_follow_one_another() {
        let mut days = super::Days::default();
        for i in 0..4000i64 {
            let ms = 1_700_000_000_000 + i * 7_300_000;
            let d = days.of(ms);
            assert_eq!((d, super::month_of(d)), (super::day(ms), super::month(ms).0));
            assert!(super::day_start(d) <= ms && ms < super::day_start(d + 1));
        }
    }
}
