//! `RiotUserSettings.ini` / `GameUserSettings.ini` parsing and in-place editing.

use super::model::{Blob, Category, Gus, category_of, entries};
use crate::json::{js_number, js_string, num};
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

const GUS_MAIN: &str = "/Script/ShooterGame.ShooterGameUserSettings";
const GUS_KEYS: [&str; 18] = [
    "ResolutionSizeX",
    "ResolutionSizeY",
    "LastUserConfirmedResolutionSizeX",
    "LastUserConfirmedResolutionSizeY",
    "DesiredScreenWidth",
    "DesiredScreenHeight",
    "LastUserConfirmedDesiredScreenWidth",
    "LastUserConfirmedDesiredScreenHeight",
    "FullscreenMode",
    "LastConfirmedFullscreenMode",
    "PreferredFullscreenMode",
    "bShouldLetterbox",
    "bLastConfirmedShouldLetterbox",
    "bUseVSync",
    "bUseDynamicResolution",
    "FrameRateLimit",
    "bUseHDRDisplayOutput",
    "HDRDisplayOutputNits",
];

pub fn gus_wanted(section: &str, key: &str) -> bool {
    section == "ScalabilityGroups" || (section == GUS_MAIN && GUS_KEYS.iter().any(|k| k.eq_ignore_ascii_case(key)))
}

static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(EAres(Bool|Int|Float|String)SettingName::[^=]+)=(.*)$").expect("regex"));
static SECTION_EXACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(.+)\]$").expect("regex"));
static SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(.+)\]\s*$").expect("regex"));

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}

fn ini_value(kind: &str, raw: &str) -> Value {
    match kind {
        "Bool" => Value::Bool(raw.to_lowercase() == "true"),
        "Int" | "Float" => js_number(raw).map_or(Value::Null, num),
        _ => {
            if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
                Value::String(serde_json::from_str(raw).unwrap_or_else(|_| raw[1..raw.len() - 1].to_owned()))
            } else {
                Value::String(raw.to_owned())
            }
        }
    }
}

pub fn ini_text(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => js_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => {
            let quote = s.contains(['"', '\\', '{', '}', '\n']) || s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace);
            if quote { serde_json::to_string(s).unwrap_or_default() } else { s.clone() }
        }
        Value::Null => "NaN".into(),
        other => other.to_string(),
    }
}

/// `RiotUserSettings.ini` -> settings blob (no keybinds).
pub fn parse_ini(text: &str) -> Blob {
    let mut blob = Blob::new();
    for line in lines(text) {
        let Some(m) = LINE.captures(line.trim()) else { continue };
        let kind = &m[2];
        let key = format!("{}Settings", kind.to_lowercase());
        let entry = json!({ "settingEnum": &m[1], "value": ini_value(kind, &m[3]) });
        if let Some(list) = blob.entry(key).or_insert_with(|| Value::Array(Vec::new())).as_array_mut() {
            list.push(entry);
        }
    }
    blob
}

pub fn parse_gus(text: &str) -> Gus {
    let mut out = Gus::new();
    let mut section = "";
    for raw in lines(text) {
        let line = raw.trim();
        if let Some(s) = SECTION_EXACT.captures(line) {
            section = s.get(1).map_or("", |g| g.as_str());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        if key.is_empty() || !gus_wanted(section, key) {
            continue;
        }
        out.entry(section.to_owned()).or_default().insert(key.to_owned(), value.to_owned());
    }
    out
}

/// Sets keys in an ini section in place (case-insensitive); `None` removes. Missing ones go at the
/// section's end.
pub fn edit_ini(text: &str, section: &str, values: &IndexMap<String, Option<String>>) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut todo: IndexMap<String, (&str, Option<&str>)> = IndexMap::new();
    for (k, v) in values {
        todo.insert(k.to_lowercase(), (k, v.as_deref()));
    }
    let mut current = String::new();
    let mut end: Option<usize> = None;
    let mut out: Vec<String> = Vec::new();
    for line in lines(text) {
        if let Some(s) = SECTION.captures(line.trim()) {
            if current == section {
                end = Some(out.len());
            }
            current = s[1].to_owned();
            out.push(line.to_owned());
            continue;
        }
        let key = match line.find('=') {
            Some(eq) if eq > 0 => line[..eq].trim().to_lowercase(),
            _ => String::new(),
        };
        let hit = if current == section { todo.shift_remove(&key) } else { None };
        match hit {
            None => out.push(line.to_owned()),
            Some((k, Some(v))) => out.push(format!("{k}={v}")),
            Some((_, None)) => {}
        }
    }
    if current == section {
        end = Some(out.len());
    }
    let add: Vec<String> = todo.values().filter_map(|(k, v)| v.map(|v| format!("{k}={v}"))).collect();
    if add.is_empty() {
        return out.join(nl);
    }
    let Some(mut end) = end else {
        out.push(format!("[{section}]"));
        out.extend(add);
        return out.join(nl);
    };
    // Keep blank lines that separate sections after the inserted keys.
    while end > 0 && out[end - 1].trim().is_empty() {
        end -= 1;
    }
    out.splice(end..end, add);
    out.join(nl)
}

/// Video part written into the account's own files. Only the files that change are returned.
pub fn merge_local(files: &super::files::LocalFiles, data: &super::model::PresetData) -> super::files::LocalFiles {
    let mut out = super::files::LocalFiles::default();
    let video: Vec<&Value> = entries(&data.blob).filter(|e| category_of(super::model::enum_of(e)) == Some(Category::Video)).collect();
    if let Some(text) = &files.ini
        && !video.is_empty()
    {
        let mut values = IndexMap::new();
        for e in entries(&parse_ini(text)) {
            if category_of(super::model::enum_of(e)) == Some(Category::Video) {
                values.insert(super::model::enum_of(e).to_owned(), None);
            }
        }
        for e in &video {
            values.insert(super::model::enum_of(e).to_owned(), Some(ini_text(&e["value"])));
        }
        let ini = edit_ini(text, "Settings", &values);
        if &ini != text {
            out.ini = Some(ini);
        }
    }
    if let (Some(original), Some(data)) = (&files.gus, &data.gus) {
        let mut gus = original.clone();
        for (section, values) in data {
            let wanted = values.iter().filter(|(k, _)| gus_wanted(section, k)).map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
            gus = edit_ini(&gus, section, &wanted);
        }
        if &gus != original {
            out.gus = Some(gus);
        }
    }
    out
}
