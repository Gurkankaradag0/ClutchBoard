//! Serde helpers: Henrik sends `null` where a value is expected, and Riot's settings blobs are
//! written back the way JavaScript would write them.

use serde::{Deserialize, Deserializer, Serializer};
use serde_json::Value;

/// `null` becomes the default value.
pub fn nd<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Declares a struct where every field tolerates being missing or `null`.
macro_rules! lenient {
    ($(#[$m:meta])* pub struct $name:ident { $($(#[$fm:meta])* pub $f:ident : $t:ty,)* }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct $name {
            $( $(#[$fm])* #[serde(default, deserialize_with = "crate::json::nd")] pub $f: $t, )*
        }
    };
}
pub(crate) use lenient;

const SAFE_INT: f64 = 9_007_199_254_740_992.0;

/// A number as JavaScript would serialize it: whole values without `.0`, non-finite as `null`.
pub fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < SAFE_INT { Value::from(n as i64) } else { serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number) }
}

pub fn ser_num<S: Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
    if n.fract() == 0.0 && n.abs() < SAFE_INT { s.serialize_i64(*n as i64) } else { s.serialize_f64(*n) }
}

/// JavaScript `Number(string)`; `None` is `NaN`.
pub fn js_number(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return Some(0.0);
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0b", 2), ("0B", 2), ("0o", 8), ("0O", 8)] {
        if let Some(digits) = s.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix).ok().map(|v| v as f64);
        }
    }
    match s {
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        _ if s.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) => s.parse().ok(),
        _ => None,
    }
}

/// JavaScript `String(number)` for the magnitudes used here.
pub fn js_string(n: f64) -> String {
    if n == 0.0 {
        "0".into()
    } else if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        format!("{n}")
    }
}

/// JavaScript `Math.round`: halves go up.
pub fn js_round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 { floor + 1.0 } else { floor }
}
