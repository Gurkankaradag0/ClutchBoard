//! Dates and relative times as the web app shows them (`Intl` output for `tr-TR` / `en-US`).
//! `lang` is the app language ("tr" or "en"); times are in the local time zone.

use crate::json::js_round;
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Timelike, Utc};

const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_TR: [&str; 12] = ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"];
const DAYS_EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DAYS_TR: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];

/// Henrik's ISO timestamps as unix ms.
pub fn parse_ms(date: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(date).ok().map(|d| d.timestamp_millis())
}

fn local<Tz: TimeZone>(ms: i64, tz: &Tz) -> Option<DateTime<Tz>> {
    Utc.timestamp_millis_opt(ms).single().map(|d| d.with_timezone(tz))
}

/// `Intl.RelativeTimeFormat` with `numeric: 'auto'` over the app's unit steps.
pub fn time_ago(then_ms: i64, now_ms: i64, lang: &str) -> String {
    const STEPS: [(usize, f64); 7] = [(0, 60.0), (1, 60.0), (2, 24.0), (3, 7.0), (4, 4.35), (5, 12.0), (6, f64::INFINITY)];
    let mut value = (then_ms - now_ms) as f64 / 1000.0;
    for (unit, size) in STEPS {
        if value.abs() < size {
            return relative(js_round(value) as i64, unit, value < 0.0, lang);
        }
        value /= size;
    }
    String::new()
}

/// `unit`: second, minute, hour, day, week, month, year. `negative` keeps the sign of a zero.
fn relative(n: i64, unit: usize, negative: bool, lang: &str) -> String {
    let tr = lang.starts_with("tr");
    let special: Option<&str> = if tr {
        match (unit, n) {
            (0, 0) => Some("şimdi"),
            (1, 0) => Some("bu dakika"),
            (2, 0) => Some("bu saat"),
            (3, -2) => Some("evvelsi gün"),
            (3, -1) => Some("dün"),
            (3, 0) => Some("bugün"),
            (3, 1) => Some("yarın"),
            (3, 2) => Some("öbür gün"),
            (4, -1) => Some("geçen hafta"),
            (4, 0) => Some("bu hafta"),
            (4, 1) => Some("gelecek hafta"),
            (5, -1) => Some("geçen ay"),
            (5, 0) => Some("bu ay"),
            (5, 1) => Some("gelecek ay"),
            (6, -1) => Some("geçen yıl"),
            (6, 0) => Some("bu yıl"),
            (6, 1) => Some("gelecek yıl"),
            _ => None,
        }
    } else {
        match (unit, n) {
            (0, 0) => Some("now"),
            (1, 0) => Some("this minute"),
            (2, 0) => Some("this hour"),
            (3, -1) => Some("yesterday"),
            (3, 0) => Some("today"),
            (3, 1) => Some("tomorrow"),
            (4, -1) => Some("last week"),
            (4, 0) => Some("this week"),
            (4, 1) => Some("next week"),
            (5, -1) => Some("last month"),
            (5, 0) => Some("this month"),
            (5, 1) => Some("next month"),
            (6, -1) => Some("last year"),
            (6, 0) => Some("this year"),
            (6, 1) => Some("next year"),
            _ => None,
        }
    };
    if let Some(s) = special {
        return s.to_owned();
    }
    let past = n < 0 || (n == 0 && negative);
    let count = crate::stats::fmt_int(n.unsigned_abs() as f64, lang);
    if tr {
        let u = ["saniye", "dakika", "saat", "gün", "hafta", "ay", "yıl"][unit];
        format!("{count} {u} {}", if past { "önce" } else { "sonra" })
    } else {
        let u = ["second", "minute", "hour", "day", "week", "month", "year"][unit];
        let s = if n.abs() == 1 { "" } else { "s" };
        if past { format!("{count} {u}{s} ago") } else { format!("in {count} {u}{s}") }
    }
}

/// Groups a match list by local calendar day.
pub fn day_key<Tz: TimeZone>(ms: i64, tz: &Tz) -> Option<NaiveDate> {
    local(ms, tz).map(|d| d.date_naive())
}

#[derive(Debug, Clone, PartialEq)]
pub enum DayLabel {
    /// `time.today`
    Today,
    /// `time.yesterday`
    Yesterday,
    Date(String),
}

pub fn day_label_in<Tz: TimeZone>(ms: i64, now_ms: i64, lang: &str, tz: &Tz) -> DayLabel {
    let Some(d) = local(ms, tz) else { return DayLabel::Date(String::new()) };
    let day = Some(d.date_naive());
    if day == day_key(now_ms, tz) {
        return DayLabel::Today;
    }
    if day == day_key(now_ms - 86_400_000, tz) {
        return DayLabel::Yesterday;
    }
    let (m, w) = (d.month0() as usize, d.weekday().num_days_from_monday() as usize);
    DayLabel::Date(if lang.starts_with("tr") { format!("{} {} {}", d.day(), MONTHS_TR[m], DAYS_TR[w]) } else { format!("{}, {} {}", DAYS_EN[w], MONTHS_EN[m], d.day()) })
}

/// `14:05` / `02:05 PM`.
pub fn clock_in<Tz: TimeZone>(ms: i64, lang: &str, tz: &Tz) -> String {
    let Some(d) = local(ms, tz) else { return String::new() };
    if lang.starts_with("tr") {
        format!("{:02}:{:02}", d.hour(), d.minute())
    } else {
        let (pm, h) = d.hour12();
        format!("{h:02}:{:02} {}", d.minute(), if pm { "PM" } else { "AM" })
    }
}

/// `dateStyle: medium, timeStyle: short`.
pub fn full_date_in<Tz: TimeZone>(ms: i64, lang: &str, tz: &Tz) -> String {
    let Some(d) = local(ms, tz) else { return String::new() };
    let m = d.month0() as usize;
    if lang.starts_with("tr") {
        let month: String = MONTHS_TR[m].chars().take(3).collect();
        format!("{} {month} {} {:02}:{:02}", d.day(), d.year(), d.hour(), d.minute())
    } else {
        let (pm, h) = d.hour12();
        format!("{} {}, {}, {h}:{:02} {}", &MONTHS_EN[m][..3], d.day(), d.year(), d.minute(), if pm { "PM" } else { "AM" })
    }
}

pub fn day_label(ms: i64, now_ms: i64, lang: &str) -> DayLabel {
    day_label_in(ms, now_ms, lang, &Local)
}

pub fn clock(ms: i64, lang: &str) -> String {
    clock_in(ms, lang, &Local)
}

pub fn full_date(ms: i64, lang: &str) -> String {
    full_date_in(ms, lang, &Local)
}
