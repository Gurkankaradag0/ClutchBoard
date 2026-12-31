//! `tr.json` and `en.json` (i18next format), plus locale-aware casing and formatting.
//! The language is process-wide, so every window switches together.

use clutchboard_core::label::Label;
use clutchboard_core::time;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Tr,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Tr, Lang::En];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Tr => "tr",
            Lang::En => "en",
        }
    }

    /// Own name, as the language select shows it.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Tr => "Türkçe",
            Lang::En => "English",
        }
    }

    pub fn parse(code: &str) -> Option<Lang> {
        match code {
            "tr" => Some(Lang::Tr),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(1);

pub fn lang() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == 0 { Lang::Tr } else { Lang::En }
}

pub fn set_lang(lang: Lang) {
    CURRENT.store(u8::from(lang == Lang::En), Ordering::Relaxed);
}

type Catalog = HashMap<String, &'static str>;

fn flatten(prefix: &str, value: &serde_json::Value, out: &mut Catalog) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                flatten(&path, value, out);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.to_owned(), Box::leak(text.clone().into_boxed_str()));
        }
        _ => {}
    }
}

fn load(json: &str) -> Catalog {
    let mut out = Catalog::new();
    if let Ok(value) = serde_json::from_str(json) {
        flatten("", &value, &mut out);
    }
    out
}

static TR: LazyLock<Catalog> = LazyLock::new(|| load(include_str!("../assets/i18n/tr.json")));
static EN: LazyLock<Catalog> = LazyLock::new(|| load(include_str!("../assets/i18n/en.json")));

fn find(key: &str) -> Option<&'static str> {
    let primary = match lang() {
        Lang::Tr => &*TR,
        Lang::En => &*EN,
    };
    primary.get(key).or_else(|| EN.get(key)).copied()
}

/// True when the key has a translation.
pub fn has(key: &str) -> bool {
    find(key).is_some()
}

/// The text of `a.b.c`; the key itself when missing (as i18next does).
pub fn t(key: &str) -> &'static str {
    if let Some(text) = find(key) {
        return text;
    }
    static MISSING: LazyLock<Mutex<HashMap<String, &'static str>>> = LazyLock::new(Default::default);
    let mut missing = MISSING.lock().unwrap_or_else(|e| e.into_inner());
    missing.entry(key.to_owned()).or_insert_with(|| Box::leak(key.to_owned().into_boxed_str()))
}

/// `t` with `{{name}}` interpolation; a `count` argument picks `key_one` / `key_other`.
pub fn t_args(key: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let count = args.iter().find(|(name, _)| *name == "count").map(|(_, v)| v.to_string());
    let plural = count.and_then(|n| find(&format!("{key}_{}", if n == "1" { "one" } else { "other" })));
    let template = plural.unwrap_or_else(|| t(key));
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start..].find("}}").map(|i| i + start) else { break };
        out.push_str(&rest[..start]);
        let name = rest[start + 2..end].trim();
        match args.iter().find(|(n, _)| *n == name) {
            Some((_, value)) => out.push_str(&value.to_string()),
            None => out.push_str(&rest[start..end + 2]),
        }
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    out
}

/// `toLocaleUpperCase(lang)`: Turkish keeps the dot of i.
pub fn upper(text: &str) -> String {
    if lang() == Lang::Tr { text.replace('i', "İ").to_uppercase() } else { text.to_uppercase() }
}

/// `toLocaleLowerCase(lang)`.
pub fn lower(text: &str) -> String {
    if lang() == Lang::Tr { text.replace('I', "ı").replace('İ', "i").to_lowercase() } else { text.to_lowercase() }
}

/// First letter of every word upper case (CSS `capitalize`).
pub fn capitalize(text: &str) -> String {
    let mut start = true;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if start {
            out.push_str(&upper(c.encode_utf8(&mut [0; 4])));
        } else {
            out.push(c);
        }
        start = c.is_whitespace();
    }
    out
}

/// `n.toFixed(digits)`, `—` when not finite.
pub fn fmt(n: f64, digits: usize) -> String {
    if n.is_finite() { format!("{n:.digits$}") } else { "—".to_owned() }
}

/// `Math.round(n).toLocaleString()`.
pub fn fmt_int(n: f64) -> String {
    let value = (n + 0.5).floor() as i64;
    let digits = value.unsigned_abs().to_string();
    let separator = if lang() == Lang::Tr { '.' } else { ',' };
    let mut out = String::new();
    if value < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

/// The settings page's byte sizes.
pub fn fmt_bytes(n: u64) -> String {
    let n = n as f64;
    if n == 0.0 {
        "0 KB".to_owned()
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1} KB", (n / 1024.0).max(0.1))
    } else {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    }
}

// Dates come from `clutchboard_core::time`; these add the language and the translated words.

/// Now in Unix milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// `timeAgo` of an instant in Unix milliseconds.
pub fn time_ago(ms: i64) -> String {
    time::time_ago(ms, now_ms(), lang().code())
}

/// "Today", "Yesterday", or `5 Ocak Pzt` / `Mon, January 5`.
pub fn day_label(ms: i64) -> String {
    match time::day_label(ms, now_ms(), lang().code()) {
        time::DayLabel::Today => t("time.today").to_owned(),
        time::DayLabel::Yesterday => t("time.yesterday").to_owned(),
        time::DayLabel::Date(date) => date,
    }
}

/// `14:05` / `02:05 PM`.
pub fn clock(ms: i64) -> String {
    time::clock(ms, lang().code())
}

/// Medium date and short time.
pub fn full_date(ms: i64) -> String {
    time::full_date(ms, lang().code())
}

/// A core [`Label`] in the current language: its translation, else its fallback.
pub fn label(label: &Label) -> String {
    let args: Vec<(&str, &dyn std::fmt::Display)> = label.args.iter().map(|(k, v)| (*k, v as &dyn std::fmt::Display)).collect();
    match &label.key {
        Some(key) if has(key) => t_args(key, &args),
        _ => label.fallback.clone(),
    }
}

/// The queue's name: translation, else Henrik's name, else a readable id.
pub fn queue_label(id: &str, name: &str) -> String {
    label(&clutchboard_core::api::queue_label(id, name))
}

#[cfg(test)]
pub(crate) static LANG_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_have_the_same_keys() {
        let mut tr: Vec<_> = TR.keys().collect();
        let mut en: Vec<_> = EN.keys().collect();
        tr.sort();
        en.sort();
        assert!(!tr.is_empty());
        assert_eq!(tr, en);
    }

    #[test]
    fn catalogs_have_the_same_placeholders() {
        let names = |text: &str| {
            let mut found: Vec<String> = text.split("{{").skip(1).filter_map(|part| part.split_once("}}")).map(|(name, _)| name.trim().to_owned()).collect();
            found.sort();
            found.dedup();
            found
        };
        for (key, tr) in TR.iter() {
            assert_eq!(names(tr), EN.get(key).map(|en| names(en)).unwrap_or_default(), "{key}");
        }
    }

    #[test]
    fn interpolation_plurals_and_casing() {
        let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_lang(Lang::Tr);
        assert_eq!(upper("istatistik"), "İSTATİSTİK");
        assert_eq!(lower("ALTIN DEMİR"), "altın demir");
        assert_eq!(t("no.such.key"), "no.such.key");
        assert_eq!(fmt_int(1_234_567.0), "1.234.567");
        set_lang(Lang::En);
        assert_eq!(fmt_int(-12_345.0), "-12,345");
    }
}
