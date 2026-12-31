//! Valorant crosshair profiles (`SavedCrosshairProfileData`) and share codes ("0;P;c;5;h;0;...").
//! A code lists only values that differ from the defaults, as `key;value` pairs grouped under
//! section markers: 0 = general, P = primary, A = aim down sights, S = sniper scope.

use crate::json::{js_number, js_round, js_string, nd, ser_num};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r: r as f64, g: g as f64, b: b as f64, a: a as f64 }
    }
}

fn rgba_ser<S: serde::Serializer>(c: &Rgba, s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeStruct;
    let mut st = s.serialize_struct("Rgba", 4)?;
    for (k, v) in [("b", c.b), ("g", c.g), ("r", c.r), ("a", c.a)] {
        st.serialize_field(k, &crate::json::num(v))?;
    }
    st.end()
}

/// Declares a crosshair struct: missing / `null` fields default, unknown ones are kept.
macro_rules! settings {
    ($name:ident { $($(#[$m:meta])* $f:ident : $t:ty,)* }) => {
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name {
            $( $(#[$m])* pub $f: $t, )*
            #[serde(flatten)]
            pub extra: Map<String, Value>,
        }
    };
}

settings!(Lines {
    #[serde(rename = "lineThickness", serialize_with = "ser_num", deserialize_with = "nd")]
    line_thickness: f64,
    #[serde(rename = "lineLength", serialize_with = "ser_num", deserialize_with = "nd")]
    line_length: f64,
    #[serde(rename = "lineLengthVertical", serialize_with = "ser_num", deserialize_with = "nd")]
    line_length_vertical: f64,
    #[serde(rename = "bAllowVertScaling", deserialize_with = "nd")]
    allow_vert_scaling: bool,
    #[serde(rename = "lineOffset", serialize_with = "ser_num", deserialize_with = "nd")]
    line_offset: f64,
    #[serde(rename = "bShowMovementError", deserialize_with = "nd")]
    show_movement_error: bool,
    #[serde(rename = "bShowShootingError", deserialize_with = "nd")]
    show_shooting_error: bool,
    #[serde(rename = "bShowMinError", deserialize_with = "nd")]
    show_min_error: bool,
    #[serde(serialize_with = "ser_num", deserialize_with = "nd")]
    opacity: f64,
    #[serde(rename = "bShowLines", deserialize_with = "nd")]
    show_lines: bool,
    #[serde(rename = "firingErrorScale", serialize_with = "ser_num", deserialize_with = "nd")]
    firing_error_scale: f64,
    #[serde(rename = "movementErrorScale", serialize_with = "ser_num", deserialize_with = "nd")]
    movement_error_scale: f64,
});

settings!(Layer {
    #[serde(serialize_with = "rgba_ser", deserialize_with = "nd")]
    color: Rgba,
    #[serde(rename = "colorCustom", serialize_with = "rgba_ser", deserialize_with = "nd")]
    color_custom: Rgba,
    #[serde(rename = "bUseCustomColor", deserialize_with = "nd")]
    use_custom_color: bool,
    #[serde(rename = "bHasOutline", deserialize_with = "nd")]
    has_outline: bool,
    #[serde(rename = "outlineThickness", serialize_with = "ser_num", deserialize_with = "nd")]
    outline_thickness: f64,
    #[serde(rename = "outlineColor", serialize_with = "rgba_ser", deserialize_with = "nd")]
    outline_color: Rgba,
    #[serde(rename = "outlineOpacity", serialize_with = "ser_num", deserialize_with = "nd")]
    outline_opacity: f64,
    #[serde(rename = "centerDotSize", serialize_with = "ser_num", deserialize_with = "nd")]
    center_dot_size: f64,
    #[serde(rename = "centerDotOpacity", serialize_with = "ser_num", deserialize_with = "nd")]
    center_dot_opacity: f64,
    #[serde(rename = "bDisplayCenterDot", deserialize_with = "nd")]
    display_center_dot: bool,
    #[serde(rename = "bFadeCrosshairWithFiringError", deserialize_with = "nd")]
    fade_with_firing_error: bool,
    #[serde(rename = "bShowSpectatedPlayerCrosshair", deserialize_with = "nd")]
    show_spectated: bool,
    #[serde(rename = "bHideCrosshair", deserialize_with = "nd")]
    hide_crosshair: bool,
    #[serde(rename = "bFixMinErrorAcrossWeapons", deserialize_with = "nd")]
    fix_min_error: bool,
    #[serde(rename = "innerLines", deserialize_with = "nd")]
    inner_lines: Lines,
    #[serde(rename = "outerLines", deserialize_with = "nd")]
    outer_lines: Lines,
});

settings!(Sniper {
    #[serde(rename = "centerDotColor", serialize_with = "rgba_ser", deserialize_with = "nd")]
    center_dot_color: Rgba,
    #[serde(rename = "centerDotColorCustom", serialize_with = "rgba_ser", deserialize_with = "nd")]
    center_dot_color_custom: Rgba,
    #[serde(rename = "bUseCustomCenterDotColor", deserialize_with = "nd")]
    use_custom_color: bool,
    #[serde(rename = "centerDotSize", serialize_with = "ser_num", deserialize_with = "nd")]
    center_dot_size: f64,
    #[serde(rename = "centerDotOpacity", serialize_with = "ser_num", deserialize_with = "nd")]
    center_dot_opacity: f64,
    #[serde(rename = "bDisplayCenterDot", deserialize_with = "nd")]
    display_center_dot: bool,
});

settings!(Profile {
    #[serde(deserialize_with = "nd")] primary: Layer,
    #[serde(rename = "aDS", deserialize_with = "nd")] ads: Layer,
    #[serde(rename = "focusMode", skip_serializing_if = "Option::is_none")] focus_mode: Option<Layer>,
    #[serde(deserialize_with = "nd")] sniper: Sniper,
    #[serde(rename = "bUsePrimaryCrosshairForADS", deserialize_with = "nd")] use_primary_for_ads: bool,
    #[serde(rename = "bUsePrimaryCrosshairForFocusMode", skip_serializing_if = "Option::is_none")] use_primary_for_focus: Option<bool>,
    #[serde(rename = "bUseCustomCrosshairOnAllPrimary", deserialize_with = "nd")] custom_on_all_primary: bool,
    #[serde(rename = "bUseAdvancedOptions", deserialize_with = "nd")] use_advanced_options: bool,
    #[serde(rename = "bScaleToResolution", skip_serializing_if = "Option::is_none")] scale_to_resolution: Option<bool>,
    #[serde(rename = "profileName", deserialize_with = "nd")] profile_name: String,
});

/// Index 8 is "custom" (hex in the code).
const COLORS: [(u8, u8, u8); 8] = [(255, 255, 255), (0, 255, 0), (127, 255, 0), (223, 255, 0), (255, 255, 0), (0, 255, 255), (255, 0, 255), (255, 0, 0)];
const CUSTOM: f64 = 8.0;

/// The game's color presets, in code order.
pub fn preset_color(i: usize) -> Rgba {
    let (r, g, b) = COLORS.get(i).copied().unwrap_or(COLORS[0]);
    Rgba::new(r, g, b, 255)
}

pub fn preset_colors() -> [Rgba; 8] {
    std::array::from_fn(preset_color)
}

fn lines(length: f64, offset: f64, opacity: f64, movement: bool) -> Lines {
    Lines {
        line_thickness: 2.0,
        line_length: length,
        line_length_vertical: length,
        line_offset: offset,
        show_movement_error: movement,
        show_shooting_error: true,
        show_min_error: true,
        opacity,
        show_lines: true,
        firing_error_scale: 1.0,
        movement_error_scale: 1.0,
        ..Default::default()
    }
}

fn layer() -> Layer {
    Layer {
        color: preset_color(0),
        color_custom: preset_color(0),
        has_outline: true,
        outline_thickness: 1.0,
        outline_color: Rgba::new(0, 0, 0, 255),
        outline_opacity: 0.5,
        center_dot_size: 2.0,
        center_dot_opacity: 1.0,
        fade_with_firing_error: true,
        show_spectated: true,
        inner_lines: lines(6.0, 3.0, 0.8, false),
        outer_lines: lines(2.0, 10.0, 0.35, true),
        ..Default::default()
    }
}

pub fn default_profile(name: &str) -> Profile {
    Profile {
        primary: layer(),
        ads: layer(),
        sniper: Sniper { center_dot_color: preset_color(7), center_dot_color_custom: preset_color(0), center_dot_size: 1.0, center_dot_opacity: 0.75, display_center_dot: true, ..Default::default() },
        use_primary_for_ads: true,
        profile_name: name.to_owned(),
        ..Default::default()
    }
}

enum Slot<'a> {
    Bool(&'a mut bool),
    Num(&'a mut f64),
}

impl Slot<'_> {
    fn value(&self) -> f64 {
        match self {
            Self::Bool(b) => f64::from(u8::from(**b)),
            Self::Num(n) => **n,
        }
    }
}

/// Code key, default, field. Order follows what the game exports.
type Fields<'a> = Vec<(&'static str, f64, Slot<'a>)>;

fn general(p: &mut Profile) -> Fields<'_> {
    vec![("p", 1.0, Slot::Bool(&mut p.use_primary_for_ads)), ("c", 0.0, Slot::Bool(&mut p.custom_on_all_primary)), ("s", 0.0, Slot::Bool(&mut p.use_advanced_options))]
}

/// Color (c/u/b) is handled separately.
fn layer_fields(l: &mut Layer) -> Fields<'_> {
    vec![
        ("h", 1.0, Slot::Bool(&mut l.has_outline)),
        ("t", 1.0, Slot::Num(&mut l.outline_thickness)),
        ("o", 0.5, Slot::Num(&mut l.outline_opacity)),
        ("d", 0.0, Slot::Bool(&mut l.display_center_dot)),
        ("z", 2.0, Slot::Num(&mut l.center_dot_size)),
        ("a", 1.0, Slot::Num(&mut l.center_dot_opacity)),
        ("f", 1.0, Slot::Bool(&mut l.fade_with_firing_error)),
        ("s", 1.0, Slot::Bool(&mut l.show_spectated)),
        ("m", 0.0, Slot::Bool(&mut l.fix_min_error)),
    ]
}

fn line_fields(l: &mut Lines, inner: bool) -> Fields<'_> {
    let pick = |a: f64, b: f64| if inner { a } else { b };
    vec![
        ("b", 1.0, Slot::Bool(&mut l.show_lines)),
        ("t", 2.0, Slot::Num(&mut l.line_thickness)),
        ("l", pick(6.0, 2.0), Slot::Num(&mut l.line_length)),
        ("v", pick(6.0, 2.0), Slot::Num(&mut l.line_length_vertical)),
        ("g", 0.0, Slot::Bool(&mut l.allow_vert_scaling)),
        ("o", pick(3.0, 10.0), Slot::Num(&mut l.line_offset)),
        ("a", pick(0.8, 0.35), Slot::Num(&mut l.opacity)),
        ("m", pick(0.0, 1.0), Slot::Bool(&mut l.show_movement_error)),
        ("s", 1.0, Slot::Num(&mut l.movement_error_scale)),
        ("f", 1.0, Slot::Bool(&mut l.show_shooting_error)),
        ("e", 1.0, Slot::Num(&mut l.firing_error_scale)),
    ]
}

fn sniper_fields(s: &mut Sniper) -> Fields<'_> {
    vec![("d", 1.0, Slot::Bool(&mut s.display_center_dot)), ("s", 1.0, Slot::Num(&mut s.center_dot_size)), ("o", 0.75, Slot::Num(&mut s.center_dot_opacity))]
}

/// Stored values are floats (0.800000011920929); codes use up to 3 decimals.
fn num(n: f64) -> String {
    js_string(js_round(n * 1000.0) / 1000.0)
}

fn channel(n: f64) -> u8 {
    js_round(n).clamp(0.0, 255.0) as u8
}

fn hex(c: Rgba) -> String {
    format!("{:02X}{:02X}{:02X}{:02X}", channel(c.r), channel(c.g), channel(c.b), channel(c.a))
}

fn parse_hex(h: &str) -> Option<Rgba> {
    if !(h.len() == 6 || h.len() == 8) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    Some(Rgba::new(n(0), n(2), n(4), if h.len() == 8 { n(6) } else { 255 }))
}

fn color_index(c: Rgba) -> Option<usize> {
    COLORS.iter().position(|&(r, g, b)| f64::from(r) == c.r && f64::from(g) == c.g && f64::from(b) == c.b)
}

fn encode_fields(out: &mut Vec<String>, fields: Fields, prefix: &str, skip: &[&str]) {
    for (key, def, slot) in fields {
        let v = num(slot.value());
        if !skip.contains(&key) && v != num(def) {
            out.push(format!("{prefix}{key}"));
            out.push(v);
        }
    }
}

fn encode_color(out: &mut Vec<String>, custom: bool, preset: Rgba, color: Rgba, def: usize, hex_key: &str) {
    match (!custom).then(|| color_index(preset)).flatten() {
        None => out.extend(["c".into(), "8".into(), hex_key.into(), hex(color), "b".into(), "1".into()]),
        Some(i) if i != def => out.extend(["c".into(), i.to_string()]),
        Some(_) => {}
    }
}

fn encode_layer(l: &Layer, primary: bool) -> Vec<String> {
    let mut l = l.clone();
    let mut out = Vec::new();
    encode_color(&mut out, l.use_custom_color, l.color, l.color_custom, 0, "u");
    encode_fields(&mut out, layer_fields(&mut l), "", if primary { &[] } else { &["f", "s"] });
    encode_fields(&mut out, line_fields(&mut l.inner_lines, true), "0", &[]);
    encode_fields(&mut out, line_fields(&mut l.outer_lines, false), "1", &[]);
    out
}

/// Share code for a profile, as accepted by the game's "Import profile code".
pub fn encode(p: &Profile) -> String {
    let mut p = p.clone();
    let mut out = vec!["0".to_owned()];
    encode_fields(&mut out, general(&mut p), "", &[]);
    out.push("P".into());
    out.extend(encode_layer(&p.primary, true));
    if !p.use_primary_for_ads {
        let ads = encode_layer(&p.ads, false);
        if !ads.is_empty() {
            out.push("A".into());
            out.extend(ads);
        }
    }
    let mut s = Vec::new();
    let sn = &mut p.sniper;
    encode_color(&mut s, sn.use_custom_color, sn.center_dot_color, sn.center_dot_color_custom, 7, "t");
    encode_fields(&mut s, sniper_fields(sn), "", &[]);
    if !s.is_empty() {
        out.push("S".into());
        out.extend(s);
    }
    out.join(";")
}

fn apply(fields: Fields, key: &str, value: &str) {
    let Some((_, _, slot)) = fields.into_iter().find(|f| f.0 == key) else { return };
    let Some(n) = js_number(value) else { return };
    match slot {
        Slot::Bool(b) => *b = n != 0.0,
        Slot::Num(x) => *x = n,
    }
}

#[derive(Default)]
struct Color {
    c: Option<f64>,
    hex: Option<Rgba>,
    custom: Option<bool>,
}

impl Color {
    fn preset(&self) -> Option<Rgba> {
        let c = self.c.filter(|c| *c < CUSTOM)?;
        // A negative or fractional index has no preset: white, like the original.
        Some(preset_color(if c >= 0.0 && c.fract() == 0.0 { c as usize } else { 0 }))
    }
}

/// Parses a share code. `None` if it isn't one. Unknown keys are ignored.
pub fn decode(code: &str, name: &str) -> Option<Profile> {
    let parts: Vec<&str> = code.trim().split(';').collect();
    if parts[0] != "0" || parts.len() < 2 {
        return None;
    }
    let mut p = default_profile(name);
    let mut section = "0";
    // Color keys can come in any order, so they're resolved per section at the end.
    let mut colors: IndexMap<&str, Color> = IndexMap::new();
    let mut i = 1;
    while i < parts.len() {
        let key = parts[i];
        if matches!(key, "P" | "A" | "S") {
            section = key;
            i += 1;
            continue;
        }
        let Some(&value) = parts.get(i + 1) else { break };
        i += 2;
        let col = colors.entry(section).or_default();
        let hex_key = if section == "S" { "t" } else { "u" };
        if section == "0" {
            apply(general(&mut p), key, value);
        } else if key == "c" {
            col.c = Some(js_number(value).unwrap_or(f64::NAN));
        } else if key == hex_key {
            col.hex = parse_hex(value);
        } else if key == "b" {
            col.custom = Some(value == "1");
        } else if section == "S" {
            apply(sniper_fields(&mut p.sniper), key, value);
        } else {
            let l = if section == "P" { &mut p.primary } else { &mut p.ads };
            let mut chars = key.chars();
            match (key.chars().count(), chars.next(), chars.as_str()) {
                (2, Some('0'), rest) => apply(line_fields(&mut l.inner_lines, true), rest, value),
                (2, Some('1'), rest) => apply(line_fields(&mut l.outer_lines, false), rest, value),
                _ => apply(layer_fields(l), key, value),
            }
        }
    }
    for (s, col) in &colors {
        let custom = col.custom == Some(true) || col.c == Some(CUSTOM);
        match *s {
            "S" => {
                p.sniper.use_custom_color = custom;
                match (custom, col.hex) {
                    (true, Some(h)) => p.sniper.center_dot_color_custom = h,
                    _ => p.sniper.center_dot_color = col.preset().unwrap_or(p.sniper.center_dot_color),
                }
            }
            "P" | "A" => {
                let l = if *s == "P" { &mut p.primary } else { &mut p.ads };
                l.use_custom_color = custom;
                match (custom, col.hex) {
                    (true, Some(h)) => l.color_custom = h,
                    _ => l.color = col.preset().unwrap_or(l.color),
                }
            }
            _ => {}
        }
    }
    if p.use_primary_for_ads {
        p.ads = p.primary.clone();
    }
    Some(p)
}

/// Outline color isn't part of the code (the game's UI keeps it black), so it's compared separately.
fn glow(l: &Layer) -> String {
    if l.has_outline { hex(l.outline_color) } else { String::new() }
}

pub fn same(a: &Profile, b: &Profile) -> bool {
    encode(a) == encode(b) && glow(&a.primary) == glow(&b.primary) && glow(&a.ads) == glow(&b.ads)
}

/// `#rrggbb`
pub fn to_css(c: Rgba) -> String {
    format!("#{}", hex(c)[..6].to_lowercase())
}

/// `#rrggbb[aa]`; without alpha, `a` is used.
pub fn from_css(v: &str, a: f64) -> Option<Rgba> {
    let h = v.replacen('#', "", 1);
    let c = parse_hex(&h)?;
    Some(Rgba { a: if h.len() == 8 { c.a } else { a }, ..c })
}

/// A preset color is stored as the preset, anything else as custom, like the game does.
pub fn is_preset(c: Rgba) -> bool {
    preset_colors().iter().any(|p| to_css(*p) == to_css(c))
}

pub fn layer_color(l: &Layer) -> Rgba {
    if l.use_custom_color { l.color_custom } else { l.color }
}
