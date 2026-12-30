use serde_json::{json, Value};

const PROFILE_KEY: &str = "EAresStringSettingName::SavedCrosshairProfileData";
const COLORS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [0, 255, 0],
    [127, 255, 0],
    [223, 255, 0],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
    [255, 0, 0],
];

pub fn current_profile(settings: &Value) -> Option<Value> {
    let value = settings["stringSettings"]
        .as_array()?
        .iter()
        .find(|entry| entry["settingEnum"] == PROFILE_KEY)?["value"]
        .as_str()?;
    let data: Value = serde_json::from_str(value).ok()?;
    let profiles = data["profiles"].as_array()?;
    let index = data["currentProfile"].as_u64().unwrap_or_default() as usize;
    profiles
        .get(index)
        .cloned()
        .or_else(|| profiles.first().cloned())
}

pub fn encode_current(settings: &Value) -> Option<String> {
    let profile = current_profile(settings)?;
    Some(encode(&profile))
}

pub fn set_current_profile(settings: &mut Value, profile: Value) -> Result<(), String> {
    let entries = settings["stringSettings"]
        .as_array_mut()
        .ok_or("Cloud settings have no stringSettings list")?;
    let entry = entries
        .iter_mut()
        .find(|entry| entry["settingEnum"] == PROFILE_KEY)
        .ok_or("Cloud settings have no crosshair profile data")?;
    let data_text = entry["value"]
        .as_str()
        .ok_or("Crosshair profile data is invalid")?;
    let mut data: Value = serde_json::from_str(data_text).map_err(|error| error.to_string())?;
    let index = data["currentProfile"].as_u64().unwrap_or_default() as usize;
    let profiles = data["profiles"]
        .as_array_mut()
        .ok_or("Crosshair profile list is invalid")?;
    let profile = if profile["bUsePrimaryCrosshairForADS"] == true {
        let mut profile = profile;
        profile["aDS"] = profile["primary"].clone();
        profile
    } else {
        profile
    };
    let target = profiles
        .get_mut(index)
        .ok_or("Current crosshair profile was not found")?;
    *target = profile;
    entry["value"] = json!(serde_json::to_string(&data).map_err(|error| error.to_string())?);
    Ok(())
}

pub fn import_profile(settings: &mut Value, name: &str, code: &str) -> Result<(), String> {
    let profile = decode(code, name.trim()).ok_or("Invalid Valorant crosshair share code")?;
    let mut data = settings["stringSettings"]
        .as_array()
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry["settingEnum"] == PROFILE_KEY)
        })
        .and_then(|entry| entry["value"].as_str())
        .and_then(|value| serde_json::from_str::<Value>(value).ok())
        .filter(|value| value["profiles"].is_array())
        .unwrap_or_else(|| json!({"currentProfile": 0, "profiles": []}));
    let profiles = data["profiles"]
        .as_array_mut()
        .ok_or("Invalid crosshair profile list")?;
    let name = profile["profileName"]
        .as_str()
        .unwrap_or("Imported crosshair");
    let index = profiles
        .iter()
        .position(|existing| existing["profileName"] == name)
        .unwrap_or_else(|| {
            profiles.push(profile.clone());
            profiles.len() - 1
        });
    if profiles.len() > 15 {
        return Err("Valorant supports at most 15 crosshair profiles".into());
    }
    profiles[index] = profile;
    data["currentProfile"] = json!(index);
    let encoded = serde_json::to_string(&data).map_err(|error| error.to_string())?;
    let settings = settings
        .as_object_mut()
        .ok_or("Cloud settings must be a JSON object")?;
    let entries = settings
        .entry("stringSettings")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("Invalid stringSettings list")?;
    if let Some(entry) = entries
        .iter_mut()
        .find(|entry| entry["settingEnum"] == PROFILE_KEY)
    {
        entry["value"] = json!(encoded);
    } else {
        entries.push(json!({"settingEnum": PROFILE_KEY, "value": encoded}));
    }
    Ok(())
}

fn rgba(rgb: [u8; 3]) -> Value {
    json!({"r": rgb[0], "g": rgb[1], "b": rgb[2], "a": 255})
}

fn lines(length: u64, offset: u64, opacity: f64, movement: bool) -> Value {
    json!({
        "lineThickness": 2,
        "lineLength": length,
        "lineLengthVertical": length,
        "bAllowVertScaling": false,
        "lineOffset": offset,
        "bShowMovementError": movement,
        "bShowShootingError": true,
        "bShowMinError": true,
        "opacity": opacity,
        "bShowLines": true,
        "firingErrorScale": 1,
        "movementErrorScale": 1
    })
}

fn layer() -> Value {
    json!({
        "color": rgba(COLORS[0]), "colorCustom": rgba(COLORS[0]), "bUseCustomColor": false,
        "bHasOutline": true, "outlineThickness": 1, "outlineColor": rgba([0,0,0]), "outlineOpacity": 0.5,
        "centerDotSize": 2, "centerDotOpacity": 1, "bDisplayCenterDot": false,
        "bFadeCrosshairWithFiringError": true, "bShowSpectatedPlayerCrosshair": true,
        "bHideCrosshair": false, "bFixMinErrorAcrossWeapons": false,
        "innerLines": lines(6,3,0.8,false), "outerLines": lines(2,10,0.35,true)
    })
}

fn default_profile(name: &str) -> Value {
    json!({
        "primary": layer(), "aDS": layer(),
        "sniper": {"centerDotColor": rgba(COLORS[7]), "centerDotColorCustom": rgba(COLORS[0]), "bUseCustomCenterDotColor": false, "centerDotSize": 1, "centerDotOpacity": 0.75, "bDisplayCenterDot": true},
        "bUsePrimaryCrosshairForADS": true, "bUseCustomCrosshairOnAllPrimary": false,
        "bUseAdvancedOptions": false, "profileName": name
    })
}

fn set(root: &mut Value, path: &[&str], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut target = root;
    for key in parents {
        let Some(next) = target.get_mut(*key) else {
            return;
        };
        target = next;
    }
    if let Some(slot) = target.get_mut(*last) {
        *slot = value;
    }
}

fn field(root: &mut Value, path: &[&str], value: &str, boolean: bool) {
    let Ok(number) = value.parse::<f64>() else {
        return;
    };
    set(
        root,
        path,
        if boolean {
            json!(number != 0.0)
        } else {
            json!(number)
        },
    );
}

fn decode(code: &str, name: &str) -> Option<Value> {
    let parts = code.trim().split(';').collect::<Vec<_>>();
    if parts.first().copied()? != "0" || parts.len() < 2 || name.is_empty() {
        return None;
    }
    let mut profile = default_profile(name);
    let mut section = "0";
    let mut color = (None::<u64>, None::<String>, false);
    let mut colors = serde_json::Map::new();
    let mut i = 1;
    while i + 1 < parts.len() {
        let key = parts[i];
        let value = parts[i + 1];
        if matches!(key, "P" | "A" | "S") {
            colors.insert(section.to_owned(), json!([color.0, color.1, color.2]));
            section = key;
            color = (None, None, false);
            i += 1;
            continue;
        }
        let prefix = if section == "A" { "aDS" } else { "primary" };
        match (section, key) {
            ("0", "p") => field(&mut profile, &["bUsePrimaryCrosshairForADS"], value, true),
            ("0", "c") => field(
                &mut profile,
                &["bUseCustomCrosshairOnAllPrimary"],
                value,
                true,
            ),
            ("0", "s") => field(&mut profile, &["bUseAdvancedOptions"], value, true),
            (_, "c") => color.0 = value.parse().ok(),
            ("P" | "A", "u") | ("S", "t") => color.1 = Some(value.to_owned()),
            (_, "b") => color.2 = value == "1",
            ("P" | "A", "h") => field(&mut profile, &[prefix, "bHasOutline"], value, true),
            ("P" | "A", "t") => field(&mut profile, &[prefix, "outlineThickness"], value, false),
            ("P" | "A", "o") => field(&mut profile, &[prefix, "outlineOpacity"], value, false),
            ("P" | "A", "d") => field(&mut profile, &[prefix, "bDisplayCenterDot"], value, true),
            ("P" | "A", "z") => field(&mut profile, &[prefix, "centerDotSize"], value, false),
            ("P" | "A", "a") => field(&mut profile, &[prefix, "centerDotOpacity"], value, false),
            ("P", "f") => field(
                &mut profile,
                &[prefix, "bFadeCrosshairWithFiringError"],
                value,
                true,
            ),
            ("P", "s") => field(
                &mut profile,
                &[prefix, "bShowSpectatedPlayerCrosshair"],
                value,
                true,
            ),
            ("P" | "A", "m") => field(
                &mut profile,
                &[prefix, "bFixMinErrorAcrossWeapons"],
                value,
                true,
            ),
            ("S", "d") => field(&mut profile, &["sniper", "bDisplayCenterDot"], value, true),
            ("S", "s") => field(&mut profile, &["sniper", "centerDotSize"], value, false),
            ("S", "o") => field(&mut profile, &["sniper", "centerDotOpacity"], value, false),
            ("P" | "A", k) if k.len() == 2 && (k.starts_with('0') || k.starts_with('1')) => {
                let part = if k.starts_with('0') {
                    "innerLines"
                } else {
                    "outerLines"
                };
                let key = &k[1..];
                let prop = match key {
                    "b" => "bShowLines",
                    "t" => "lineThickness",
                    "l" => "lineLength",
                    "v" => "lineLengthVertical",
                    "g" => "bAllowVertScaling",
                    "o" => "lineOffset",
                    "a" => "opacity",
                    "m" => "bShowMovementError",
                    "s" => "movementErrorScale",
                    "f" => "bShowShootingError",
                    "e" => "firingErrorScale",
                    _ => "",
                };
                if !prop.is_empty() {
                    field(
                        &mut profile,
                        &[prefix, part, prop],
                        value,
                        matches!(
                            prop,
                            "bShowLines"
                                | "bAllowVertScaling"
                                | "bShowMovementError"
                                | "bShowShootingError"
                        ),
                    );
                }
            }
            _ => {}
        }
        i += 2;
    }
    colors.insert(section.to_owned(), json!([color.0, color.1, color.2]));
    for (section, value) in colors {
        let Some(values) = value.as_array() else {
            continue;
        };
        let color = (
            values.first().and_then(Value::as_u64),
            values.get(1).and_then(Value::as_str).map(str::to_owned),
            values.get(2).and_then(Value::as_bool).unwrap_or(false),
        );
        apply_color(&mut profile, &section, &color);
    }
    if profile["bUsePrimaryCrosshairForADS"] == true {
        profile["aDS"] = profile["primary"].clone();
    }
    Some(profile)
}

fn apply_color(profile: &mut Value, section: &str, color: &(Option<u64>, Option<String>, bool)) {
    let custom = color.2 || color.0 == Some(8);
    let path = if section == "S" {
        "sniper"
    } else if section == "A" {
        "aDS"
    } else {
        "primary"
    };
    if section == "S" {
        set(profile, &[path, "bUseCustomCenterDotColor"], json!(custom));
        if custom {
            if let Some(hex) = &color.1 {
                if let Some(c) = parse_hex(hex) {
                    set(profile, &[path, "centerDotColorCustom"], c);
                }
            }
        } else if let Some(index) = color.0.filter(|index| *index < 8) {
            set(
                profile,
                &[path, "centerDotColor"],
                rgba(COLORS[index as usize]),
            );
        }
    } else {
        set(profile, &[path, "bUseCustomColor"], json!(custom));
        if custom {
            if let Some(hex) = &color.1 {
                if let Some(c) = parse_hex(hex) {
                    set(profile, &[path, "colorCustom"], c);
                }
            }
        } else if let Some(index) = color.0.filter(|index| *index < 8) {
            set(profile, &[path, "color"], rgba(COLORS[index as usize]));
        }
    }
}

fn parse_hex(value: &str) -> Option<Value> {
    let value = value.strip_prefix('#').unwrap_or(value);
    if !value.is_ascii() || (value.len() != 6 && value.len() != 8) {
        return None;
    }
    let byte = |index| u8::from_str_radix(value.get(index..index + 2)?, 16).ok();
    Some(
        json!({"r":byte(0)?,"g":byte(2)?,"b":byte(4)?,"a":if value.len() == 8 { byte(6)? } else { 255 }}),
    )
}

fn encode(profile: &Value) -> String {
    let mut output = vec!["0".to_owned()];
    for (key, path, default) in [
        ("p", &["bUsePrimaryCrosshairForADS"][..], 1.0),
        ("c", &["bUseCustomCrosshairOnAllPrimary"][..], 0.0),
        ("s", &["bUseAdvancedOptions"][..], 0.0),
    ] {
        let value = profile
            .pointer(&format!("/{}", path[0]))
            .map(num)
            .unwrap_or(default);
        if value != default {
            output.extend([key.into(), number(value)]);
        }
    }
    for section in ["P", "A"] {
        if section == "A" && profile["bUsePrimaryCrosshairForADS"] == true {
            continue;
        }
        output.push(section.into());
        let layer = &profile[if section == "P" { "primary" } else { "aDS" }];
        encode_color(
            &mut output,
            layer["bUseCustomColor"].as_bool().unwrap_or(false),
            &layer["color"],
            &layer["colorCustom"],
            0,
            "u",
        );
        for (key, prop, default) in [
            ("h", "bHasOutline", 1.0),
            ("t", "outlineThickness", 1.0),
            ("o", "outlineOpacity", 0.5),
            ("d", "bDisplayCenterDot", 0.0),
            ("z", "centerDotSize", 2.0),
            ("a", "centerDotOpacity", 1.0),
            ("f", "bFadeCrosshairWithFiringError", 1.0),
            ("s", "bShowSpectatedPlayerCrosshair", 1.0),
            ("m", "bFixMinErrorAcrossWeapons", 0.0),
        ] {
            if section == "A" && matches!(key, "f" | "s") {
                continue;
            }
            append_num(&mut output, key, num(&layer[prop]), default);
        }
        for (part, prefix, len, offset, opacity, movement) in [
            ("innerLines", "0", 6.0, 3.0, 0.8, 0.0),
            ("outerLines", "1", 2.0, 10.0, 0.35, 1.0),
        ] {
            let lines = &layer[part];
            for (key, prop, default) in [
                ("b", "bShowLines", 1.0),
                ("t", "lineThickness", 2.0),
                ("l", "lineLength", len),
                ("v", "lineLengthVertical", len),
                ("g", "bAllowVertScaling", 0.0),
                ("o", "lineOffset", offset),
                ("a", "opacity", opacity),
                ("m", "bShowMovementError", movement),
                ("s", "movementErrorScale", 1.0),
                ("f", "bShowShootingError", 1.0),
                ("e", "firingErrorScale", 1.0),
            ] {
                append_num(
                    &mut output,
                    &format!("{prefix}{key}"),
                    num(&lines[prop]),
                    default,
                );
            }
        }
    }
    let sniper = &profile["sniper"];
    let mut scope = Vec::new();
    encode_color(
        &mut scope,
        sniper["bUseCustomCenterDotColor"]
            .as_bool()
            .unwrap_or(false),
        &sniper["centerDotColor"],
        &sniper["centerDotColorCustom"],
        7,
        "t",
    );
    for (key, prop, default) in [
        ("d", "bDisplayCenterDot", 1.0),
        ("s", "centerDotSize", 1.0),
        ("o", "centerDotOpacity", 0.75),
    ] {
        append_num(&mut scope, key, num(&sniper[prop]), default);
    }
    if !scope.is_empty() {
        output.push("S".into());
        output.extend(scope);
    }
    output.join(";")
}

fn num(value: &Value) -> f64 {
    value
        .as_bool()
        .map(|enabled| if enabled { 1.0 } else { 0.0 })
        .or_else(|| value.as_f64())
        .unwrap_or_default()
}
fn number(value: f64) -> String {
    format!("{}", (value * 1000.0).round() / 1000.0)
}
fn append_num(output: &mut Vec<String>, key: &str, value: f64, default: f64) {
    if number(value) != number(default) {
        output.extend([key.into(), number(value)]);
    }
}
fn hex(value: &Value) -> String {
    ["r", "g", "b", "a"]
        .iter()
        .map(|key| format!("{:02X}", value[*key].as_u64().unwrap_or(255).min(255)))
        .collect()
}
fn color_index(value: &Value) -> Option<usize> {
    COLORS
        .iter()
        .position(|rgb| value["r"] == rgb[0] && value["g"] == rgb[1] && value["b"] == rgb[2])
}
fn encode_color(
    out: &mut Vec<String>,
    custom: bool,
    preset: &Value,
    custom_color: &Value,
    default: usize,
    hex_key: &str,
) {
    if custom || color_index(preset).is_none() {
        out.extend([
            "c".into(),
            "8".into(),
            hex_key.into(),
            hex(custom_color),
            "b".into(),
            "1".into(),
        ]);
    } else if let Some(index) = color_index(preset) {
        if index != default {
            out.extend(["c".into(), index.to_string()]);
        }
    }
}
