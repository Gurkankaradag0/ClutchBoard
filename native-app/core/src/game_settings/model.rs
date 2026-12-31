//! Settings blob, presets, pending work and the pure edits on them.
//! The cloud blob and crosshair profiles stay raw JSON so unknown fields survive a write.

use crate::crosshair::{self, Profile};
use crate::json::nd;
use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Crosshair,
    Keybinds,
    Mouse,
    Audio,
    Video,
    Other,
}

pub const CATEGORIES: [Category; 6] = [Category::Crosshair, Category::Keybinds, Category::Mouse, Category::Audio, Category::Video, Category::Other];

impl Category {
    /// Label key `gs.categories.<name>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Crosshair => "gs.categories.crosshair",
            Self::Keybinds => "gs.categories.keybinds",
            Self::Mouse => "gs.categories.mouse",
            Self::Audio => "gs.categories.audio",
            Self::Video => "gs.categories.video",
            Self::Other => "gs.categories.other",
        }
    }
}

/// Unknown names are dropped.
pub(crate) fn categories<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Category>, D::Error> {
    let raw: Option<Vec<Value>> = Deserialize::deserialize(d)?;
    Ok(raw.unwrap_or_default().into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// The roaming settings object Riot stores (`boolSettings`, ..., `actionMappings`).
pub type Blob = Map<String, Value>;
/// Video settings from `GameUserSettings.ini`, by section.
pub type Gus = IndexMap<String, IndexMap<String, String>>;

pub const ARRAYS: [&str; 4] = ["boolSettings", "intSettings", "floatSettings", "stringSettings"];
/// Agent keybind profiles live next to `actionMappings`.
const PROFILE_LISTS: [&str; 2] = ["settingsProfiles", "settingsProfileData"];
pub const PROFILE_KEY: &str = "EAresStringSettingName::SavedCrosshairProfileData";
/// 15 since patch 5.04.
pub const MAX_PROFILES: usize = 15;
/// The general (not agent specific) keybind profile.
pub const GENERAL: &str = "None";

pub fn list<'a>(blob: &'a Blob, key: &str) -> &'a [Value] {
    blob.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

pub fn entries(blob: &Blob) -> impl Iterator<Item = &Value> {
    ARRAYS.iter().flat_map(|k| list(blob, k))
}

pub fn enum_of(entry: &Value) -> &str {
    entry["settingEnum"].as_str().unwrap_or("")
}

/// `EAresBoolSettingName::Foo` -> `Foo`.
pub fn setting_name(e: &str) -> &str {
    match e.find("::") {
        Some(i) => &e[i + 2..],
        None => e.char_indices().nth(1).map_or("", |(i, _)| &e[i..]),
    }
}

/// `aB_cD` -> words, as the settings screens label keys.
pub fn humanize(s: &str) -> String {
    static A: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z0-9])([A-Z])").expect("regex"));
    static B: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Z]+)([A-Z][a-z])").expect("regex"));
    let s = A.replace_all(s, "${1} ${2}");
    B.replace_all(&s, "${1} ${2}").replace('_', " ")
}

/// Device handles, monitor ids, onboarding flags: never copied between accounts.
static MACHINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(VoiceDevice\w*Handle|DefaultMonitorDeviceID|PreferredMonitorDeviceID|PreferredGamePods)$|^(HasSeen|HasAccepted|HasEver|HasCompleted|HasAcknowledged|LastSeen|LastAccepted)|Complete$",
    )
    .expect("regex")
});
static VIDEO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"Quality$|^AntiAliasing$|Anisotropic|Vignette|VSync|Clarity|Sharpen|Bloom|Distortion|Shadow|Reflex|Framerate|FrameRate|^MaxFPS|Gamma|Brightness|Letterbox|Resolution").expect("regex")
});
static AUDIO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Volume|Music|^Mic|Voice|HRTF|Audio|Sound").expect("regex"));
static MOUSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Mouse|Sensitivity|^Gamepad|Invert").expect("regex"));

/// `None` = machine specific. Only the profile list counts for crosshair; old flat keys are ignored.
pub fn category_of(setting_enum: &str) -> Option<Category> {
    let n = setting_name(setting_enum);
    if MACHINE.is_match(n) {
        return None;
    }
    if setting_enum == PROFILE_KEY {
        return Some(Category::Crosshair);
    }
    if n.contains("Crosshair") {
        return None;
    }
    Some(if n.starts_with("PlayerPerf") {
        Category::Other
    } else if AUDIO.is_match(n) {
        Category::Audio
    } else if MOUSE.is_match(n) {
        Category::Mouse
    } else if VIDEO.is_match(n) {
        Category::Video
    } else {
        Category::Other
    })
}

// ---- Crosshair profiles inside the blob ----

#[derive(Debug, Clone)]
pub struct ProfileData {
    pub current: usize,
    /// As stored, one per profile.
    pub raw: Vec<Value>,
    /// The whole stored object, so unknown fields survive.
    object: Map<String, Value>,
}

impl ProfileData {
    /// Typed profile for display / editing.
    pub fn profile(&self, i: usize) -> Option<Profile> {
        serde_json::from_value(self.raw.get(i)?.clone()).ok()
    }

    pub fn profiles(&self) -> Vec<Profile> {
        (0..self.raw.len()).map(|i| self.profile(i).unwrap_or_default()).collect()
    }
}

pub fn profile_value(p: &Profile) -> Value {
    serde_json::to_value(p).unwrap_or(Value::Null)
}

pub fn read_profiles(blob: &Blob) -> Option<ProfileData> {
    let text = list(blob, "stringSettings").iter().find(|e| enum_of(e) == PROFILE_KEY)?["value"].as_str()?;
    let object: Map<String, Value> = serde_json::from_str(text).ok()?;
    let raw = object.get("profiles")?.as_array()?.clone();
    let current = object.get("currentProfile").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
    Some(ProfileData { current, raw, object })
}

fn write_profiles(blob: &mut Blob, mut data: ProfileData) {
    data.object.insert("currentProfile".into(), Value::from(data.current));
    data.object.insert("profiles".into(), Value::Array(data.raw));
    let value = serde_json::to_string(&data.object).unwrap_or_default();
    let mut list: Vec<Value> = list(blob, "stringSettings").iter().filter(|e| enum_of(e) != PROFILE_KEY).cloned().collect();
    list.push(json!({ "settingEnum": PROFILE_KEY, "value": value }));
    blob.insert("stringSettings".into(), Value::Array(list));
}

/// The selected profile (else the first).
pub fn current_profile(blob: &Blob) -> Option<Profile> {
    let d = read_profiles(blob)?;
    let i = if d.current < d.raw.len() { d.current } else { 0 };
    d.profile(i)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CrosshairResult {
    Added,
    Exists,
    Full,
}

/// Adds `profile` without touching existing ones and makes it current; reuses an identical one.
pub fn add_crosshair(blob: &mut Blob, profile: &Profile, fallback_name: &str) -> CrosshairResult {
    let mut data = read_profiles(blob).unwrap_or_else(|| ProfileData { current: 0, raw: vec![profile_value(&crosshair::default_profile(fallback_name))], object: Map::new() });
    let existing = data.profiles();
    let result = if let Some(i) = existing.iter().position(|p| crosshair::same(p, profile)) {
        data.current = i;
        CrosshairResult::Exists
    } else if data.raw.len() >= MAX_PROFILES {
        return CrosshairResult::Full;
    } else {
        let base = if profile.profile_name.is_empty() { fallback_name } else { &profile.profile_name };
        let mut name = base.to_owned();
        let mut i = 2;
        while existing.iter().any(|p| p.profile_name == name) {
            name = format!("{base} ({i})");
            i += 1;
        }
        let mut add = profile.clone();
        add.profile_name = name;
        data.raw.push(profile_value(&add));
        data.current = data.raw.len() - 1;
        CrosshairResult::Added
    };
    write_profiles(blob, data);
    result
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileMatch {
    pub name: String,
    pub code: String,
}

pub fn profile_match(p: &Profile) -> ProfileMatch {
    ProfileMatch { name: p.profile_name.clone(), code: crosshair::encode(p) }
}

/// Edits to existing crosshair profiles, matched by name and code when applied (the list may have
/// changed by then).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CrosshairOp {
    Update {
        #[serde(rename = "match")]
        target: ProfileMatch,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<Value>,
    },
    Delete {
        #[serde(rename = "match")]
        target: ProfileMatch,
    },
    Select {
        #[serde(rename = "match")]
        target: ProfileMatch,
    },
}

/// Applies ops in place; returns how many found their profile. The game needs at least one profile.
pub fn apply_crosshair_ops(blob: &mut Blob, ops: &[CrosshairOp]) -> usize {
    let Some(mut data) = read_profiles(blob) else { return 0 };
    let mut done = 0;
    for op in ops {
        let (CrosshairOp::Update { target, .. } | CrosshairOp::Delete { target } | CrosshairOp::Select { target }) = op;
        let found = data.profiles().iter().position(|p| p.profile_name == target.name && crosshair::encode(p) == target.code);
        let Some(i) = found else { continue };
        match op {
            CrosshairOp::Update { profile: Some(p), .. } => data.raw[i] = p.clone(),
            CrosshairOp::Update { profile: None, .. } => {}
            CrosshairOp::Select { .. } => data.current = i,
            CrosshairOp::Delete { .. } => {
                if data.raw.len() <= 1 {
                    continue;
                }
                data.raw.remove(i);
                if data.current > i {
                    data.current -= 1;
                } else if data.current == i {
                    data.current = 0;
                }
            }
        }
        done += 1;
    }
    write_profiles(blob, data);
    done
}

// ---- Single settings ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(rename = "settingEnum")]
    pub setting_enum: String,
    pub value: Value,
}

/// Single-setting edits; unlike presets, nothing else in the category changes. Removing = back to
/// default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    #[serde(default)]
    pub set: Vec<Entry>,
    #[serde(default)]
    pub remove: Vec<String>,
}

impl Patch {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.remove.is_empty()
    }
}

fn array_of(setting_enum: &str) -> Option<&'static str> {
    static KIND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^EAres(\w+?)SettingName::").expect("regex"));
    Some(match &KIND.captures(setting_enum)?[1] {
        "Bool" => "boolSettings",
        "Int" => "intSettings",
        "Float" => "floatSettings",
        "String" => "stringSettings",
        _ => return None,
    })
}

pub fn apply_patch(blob: &mut Blob, patch: &Patch) {
    let touched = |e: &Value| patch.set.iter().any(|s| s.setting_enum == enum_of(e)) || patch.remove.iter().any(|r| r == enum_of(e));
    for k in ARRAYS {
        if let Some(list) = blob.get_mut(k).and_then(Value::as_array_mut) {
            list.retain(|e| !touched(e));
        }
    }
    for e in &patch.set {
        let Some(k) = array_of(&e.setting_enum) else { continue };
        let slot = blob.entry(k).or_insert_with(|| Value::Array(Vec::new()));
        if !slot.is_array() {
            *slot = Value::Array(Vec::new());
        }
        if let Some(list) = slot.as_array_mut() {
            list.push(json!({ "settingEnum": e.setting_enum, "value": e.value }));
        }
    }
}

pub fn merge_patch(a: &Patch, b: &Patch) -> Patch {
    let later = |x: &str| b.set.iter().any(|e| e.setting_enum == x) || b.remove.iter().any(|r| r == x);
    Patch { set: a.set.iter().filter(|e| !later(&e.setting_enum)).chain(&b.set).cloned().collect(), remove: a.remove.iter().filter(|r| !later(r)).chain(&b.remove).cloned().collect() }
}

// ---- Keybinds ----

/// One binding slot; `key: "None"` = explicitly unbound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bind {
    pub key: String,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub cmd: bool,
    #[serde(default)]
    pub tap_hold_type: String,
}

impl Default for Bind {
    /// Unbound.
    fn default() -> Self {
        Self { key: "None".into(), shift: false, ctrl: false, alt: false, cmd: false, tap_hold_type: "None".into() }
    }
}

/// Keybind edits. Agent profiles are named by `character`; `"None"` is the general profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeyOp {
    Set { character: String, action: String, index: u64, bind: Bind },
    Reset { character: String, action: String },
    AddProfile { character: String },
    RemoveProfile { character: String },
}

fn character(m: &Value) -> &str {
    m["characterName"].as_str().unwrap_or(GENERAL)
}

fn bind_index(m: &Value) -> u64 {
    m["bindIndex"].as_u64().unwrap_or(0)
}

fn mapping_name(m: &Value) -> &str {
    m["name"].as_str().unwrap_or("")
}

pub fn agent_profiles(blob: &Blob) -> Vec<String> {
    list(blob, "settingsProfiles").iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// Applies keybind ops in place. A new agent profile starts as a copy of the general binds, like
/// the game does.
pub fn apply_key_ops(blob: &mut Blob, ops: &[KeyOp]) {
    let mut maps = list(blob, "actionMappings").to_vec();
    let mut profiles = agent_profiles(blob);
    let mut data = list(blob, "settingsProfileData").to_vec();
    for op in ops {
        match op {
            KeyOp::Set { character: c, action, index, bind } => {
                maps.retain(|m| !(character(m) == c && mapping_name(m) == action && bind_index(m) == *index));
                let mut m = json!({ "name": action, "characterName": c, "bindIndex": index });
                if let (Some(out), Ok(Value::Object(fields))) = (m.as_object_mut(), serde_json::to_value(bind)) {
                    out.extend(fields);
                }
                maps.push(m);
            }
            KeyOp::Reset { character: c, action } => maps.retain(|m| !(character(m) == c && mapping_name(m) == action)),
            KeyOp::AddProfile { character: c } => {
                if profiles.contains(c) {
                    continue;
                }
                profiles.push(c.clone());
                if !data.iter().any(|d| d["profileName"] == GENERAL) {
                    data.insert(0, json!({ "presetIndex": 0, "profileName": GENERAL }));
                }
                // -1 is what the game stores for agent profiles with their own binds.
                data.push(json!({ "presetIndex": -1, "profileName": c }));
                let copy: Vec<Value> = maps
                    .iter()
                    .filter(|m| character(m) == GENERAL)
                    .map(|m| {
                        let mut m = m.clone();
                        m["characterName"] = Value::String(c.clone());
                        m
                    })
                    .collect();
                maps.extend(copy);
            }
            KeyOp::RemoveProfile { character: c } => {
                profiles.retain(|p| p != c);
                data.retain(|d| d["profileName"].as_str() != Some(c));
                maps.retain(|m| character(m) != c);
            }
        }
    }
    blob.insert("actionMappings".into(), Value::Array(maps));
    blob.insert("settingsProfiles".into(), Value::Array(profiles.into_iter().map(Value::String).collect()));
    blob.insert("settingsProfileData".into(), Value::Array(data));
}

/// One row of the keybind table.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionRow {
    pub action: String,
    /// Primary and secondary mappings as stored.
    pub binds: [Option<Bind>; 2],
}

fn bind_of(m: &Value) -> Bind {
    let flag = |k: &str| m[k].as_bool().unwrap_or(false);
    Bind {
        key: m["key"].as_str().unwrap_or("None").to_owned(),
        shift: flag("shift"),
        ctrl: flag("ctrl"),
        alt: flag("alt"),
        cmd: flag("cmd"),
        tap_hold_type: m["tapHoldType"].as_str().unwrap_or("None").to_owned(),
    }
}

/// Rows of one profile, sorted by action name.
pub fn action_rows(blob: &Blob, profile: &str) -> Vec<ActionRow> {
    let maps: Vec<&Value> = list(blob, "actionMappings").iter().filter(|m| character(m) == profile).collect();
    let mut actions: Vec<&str> = maps.iter().map(|m| mapping_name(m)).collect();
    actions.sort_unstable();
    actions.dedup();
    actions
        .into_iter()
        .map(|a| {
            let slot = |i| maps.iter().find(|m| mapping_name(m) == a && bind_index(m) == i).map(|m| bind_of(m));
            ActionRow { action: a.to_owned(), binds: [slot(0), slot(1)] }
        })
        .collect()
}

/// A physical key (`KeyboardEvent.code` names, as egui/winit key codes map to) -> the Unreal key name
/// the game stores. Letters and F-keys map 1:1. Mouse: `LeftMouseButton`, `MiddleMouseButton`,
/// `RightMouseButton`, `ThumbMouseButton`, `ThumbMouseButton2`, `MouseScrollUp`, `MouseScrollDown`.
pub fn ue_key(code: &str) -> Option<String> {
    const DIGITS: [&str; 10] = ["Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];
    let digit = |s: &str| if s.len() == 1 { s.parse::<usize>().ok().map(|d| DIGITS[d]) } else { None };
    if let Some(k) = code.strip_prefix("Key")
        && k.len() == 1
        && k.as_bytes()[0].is_ascii_uppercase()
    {
        return Some(k.to_owned());
    }
    if let Some(n) = code.strip_prefix('F')
        && (1..=2).contains(&n.len())
        && n.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(code.to_owned());
    }
    if let Some(d) = code.strip_prefix("Digit").and_then(digit) {
        return Some(d.to_owned());
    }
    if let Some(d) = code.strip_prefix("Numpad").and_then(digit) {
        return Some(format!("NumPad{d}"));
    }
    Some(
        match code {
            "Space" => "SpaceBar",
            "Enter" | "NumpadEnter" => "Enter",
            "Tab" => "Tab",
            "Backspace" => "BackSpace",
            "CapsLock" => "CapsLock",
            "ShiftLeft" => "LeftShift",
            "ShiftRight" => "RightShift",
            "ControlLeft" => "LeftControl",
            "ControlRight" => "RightControl",
            "AltLeft" => "LeftAlt",
            "AltRight" => "RightAlt",
            "ArrowUp" => "Up",
            "ArrowDown" => "Down",
            "ArrowLeft" => "Left",
            "ArrowRight" => "Right",
            "Insert" => "Insert",
            "Delete" => "Delete",
            "Home" => "Home",
            "End" => "End",
            "PageUp" => "PageUp",
            "PageDown" => "PageDown",
            "Minus" => "Hyphen",
            "Equal" => "Equals",
            "BracketLeft" => "LeftBracket",
            "BracketRight" => "RightBracket",
            "Semicolon" => "Semicolon",
            "Quote" => "Apostrophe",
            "Backquote" => "Tilde",
            "Backslash" | "IntlBackslash" => "Backslash",
            "Comma" => "Comma",
            "Period" => "Period",
            "Slash" => "Slash",
            "NumpadAdd" => "Add",
            "NumpadSubtract" => "Subtract",
            "NumpadMultiply" => "Multiply",
            "NumpadDivide" => "Divide",
            "NumpadDecimal" => "Decimal",
            _ => return None,
        }
        .to_owned(),
    )
}

// ---- Presets and state ----

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetData {
    #[serde(default, deserialize_with = "nd")]
    pub blob: Blob,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gus: Option<Gus>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub puuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "nd", serialize_with = "crate::json::ser_num")]
    pub created_at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(deserialize_with = "categories")]
    pub categories: Vec<Category>,
    pub data: PresetData,
}

impl Preset {
    pub fn new(name: &str, categories: Vec<Category>, data: PresetData, source: Option<Source>) -> Self {
        Self { id: uuid::Uuid::new_v4().to_string(), name: name.to_owned(), created_at: crate::fsutil::now_ms() as f64, source, categories, data }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    pub label: String,
    #[serde(deserialize_with = "categories")]
    pub categories: Vec<Category>,
    pub data: PresetData,
    #[serde(deserialize_with = "nd", serialize_with = "crate::json::ser_num")]
    pub at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ops: Option<Vec<CrosshairOp>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Patch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_ops: Option<Vec<KeyOp>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Auto {
    pub enabled: bool,
    #[serde(deserialize_with = "categories")]
    pub categories: Vec<Category>,
}

impl Default for Auto {
    fn default() -> Self {
        Self { enabled: false, categories: CATEGORIES.to_vec() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NameTag {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tag: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GsState {
    #[serde(deserialize_with = "nd")]
    pub presets: Vec<Preset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_id: Option<String>,
    #[serde(deserialize_with = "nd")]
    pub auto: Auto,
    /// puuid -> id of the default preset last auto applied to it.
    #[serde(deserialize_with = "nd")]
    pub applied: IndexMap<String, String>,
    #[serde(deserialize_with = "nd")]
    pub pending: IndexMap<String, Vec<Pending>>,
    #[serde(deserialize_with = "nd")]
    pub excluded: Vec<String>,
    #[serde(deserialize_with = "nd")]
    pub names: IndexMap<String, NameTag>,
    /// puuid -> when Henrik last had no name for it.
    #[serde(deserialize_with = "nd")]
    pub name_misses: IndexMap<String, f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl GsState {
    pub fn default_preset(&self) -> Option<&Preset> {
        let id = self.default_id.as_deref()?;
        self.presets.iter().find(|p| p.id == id)
    }
}

/// Per-key union; the newer source wins. Keybinds only exist in the cloud copy.
pub fn combine(ini: Option<Blob>, cloud: Option<(f64, Blob)>, ini_at: f64) -> Blob {
    let Some((cloud_at, cloud)) = cloud else { return ini.unwrap_or_default() };
    let Some(ini) = ini else { return cloud };
    let (older, newer) = if ini_at > cloud_at { (&cloud, &ini) } else { (&ini, &cloud) };
    let mut out = cloud.clone();
    for k in ARRAYS {
        let mut map: IndexMap<&str, &Value> = IndexMap::new();
        for e in list(older, k).iter().chain(list(newer, k)) {
            map.insert(enum_of(e), e);
        }
        out.insert(k.to_owned(), Value::Array(map.into_values().cloned().collect()));
    }
    out
}

/// Only the parts of a view (or preset) in the given categories.
pub fn pick(blob: &Blob, gus: Option<&Gus>, cats: &[Category]) -> PresetData {
    let mut out = Blob::new();
    for k in ARRAYS {
        let picked: Vec<Value> = list(blob, k).iter().filter(|e| category_of(enum_of(e)).is_some_and(|c| cats.contains(&c))).cloned().collect();
        if !picked.is_empty() {
            out.insert(k.to_owned(), Value::Array(picked));
        }
    }
    if cats.contains(&Category::Keybinds) {
        for k in ["actionMappings", "axisMappings"].into_iter().chain(PROFILE_LISTS) {
            if let Some(v) = blob.get(k).filter(|v| !v.is_null()) {
                out.insert(k.to_owned(), v.clone());
            }
        }
    }
    let gus = gus.filter(|g| cats.contains(&Category::Video) && !g.is_empty()).cloned();
    PresetData { blob: out, gus }
}

/// Categories a preset actually has data for.
pub fn present_categories(data: &PresetData) -> Vec<Category> {
    CATEGORIES
        .into_iter()
        .filter(|&c| match c {
            Category::Keybinds => !list(&data.blob, "actionMappings").is_empty(),
            Category::Video if data.gus.is_some() => true,
            _ => entries(&data.blob).any(|e| category_of(enum_of(e)) == Some(c)),
        })
        .collect()
}

/// Replaces the target's settings in `cats` with the preset's; everything else stays.
pub fn merge_settings(target: &Blob, data: &PresetData, cats: &[Category], fallback_name: &str) -> (Blob, Option<CrosshairResult>) {
    let mut blob = target.clone();
    let taken = |c: Option<Category>| c.is_some_and(|c| c != Category::Crosshair && cats.contains(&c));
    for k in ARRAYS {
        let mut next: Vec<Value> = list(&blob, k).iter().filter(|e| !taken(category_of(enum_of(e)))).cloned().collect();
        next.extend(list(&data.blob, k).iter().filter(|e| taken(category_of(enum_of(e)))).cloned());
        blob.insert(k.to_owned(), Value::Array(next));
    }
    let present = |k: &str| data.blob.get(k).filter(|v| !v.is_null()).cloned();
    if cats.contains(&Category::Keybinds)
        && let Some(maps) = present("actionMappings")
    {
        blob.insert("actionMappings".into(), maps);
        for k in ["axisMappings"].into_iter().chain(PROFILE_LISTS) {
            if let Some(v) = present(k) {
                blob.insert(k.to_owned(), v);
            }
        }
    }
    let profile = if cats.contains(&Category::Crosshair) { current_profile(&data.blob) } else { None };
    let result = profile.map(|p| add_crosshair(&mut blob, &p, fallback_name));
    (blob, result)
}
