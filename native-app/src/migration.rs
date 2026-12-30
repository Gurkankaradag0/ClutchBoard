use serde_json::{Map, Value};
use std::path::Path;

const SOURCE_FILE: &str = "native-migration.json";
const IMPORTED_FILE: &str = "native-imported.json";
const PREFERENCES_FILE: &str = "native-preferences.json";

// WebView2 localStorage is stored below
// `%LOCALAPPDATA%\ClutchBoard\WebView\EBWebView\Default\Local Storage\leveldb`.
// Those `.ldb`/`.log` files are Chromium LevelDB tables, not a stable key/value export format.
// Do not scrape them here: WebView2 may still have them open, records may be compressed or
// tombstoned, and Chromium can change the on-disk encoding. The native installer launches the
// allowlisted JSON exporter before replacing an old install when this folder exists. Keep it
// intact so a later retry remains possible if import fails; native startup never parses it.

/// Imports the supported, non-secret WebView state once.
///
/// The result keeps the original localStorage keys under a structured `values` object so native
/// screens can migrate their own state without parsing the Chromium storage database. The API
/// key is deliberately excluded; it already lives in `settings.json`.
pub fn import_webview_state(app_data_dir: &Path) -> Result<bool, String> {
    let imported_path = app_data_dir.join(IMPORTED_FILE);
    if imported_path.exists() {
        return Ok(false);
    }

    let source_path = app_data_dir.join(SOURCE_FILE);
    let source_text = match std::fs::read_to_string(&source_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("Could not read native migration data: {error}")),
    };
    let source: Value = serde_json::from_str(&source_text)
        .map_err(|error| format!("Invalid native migration data: {error}"))?;
    if source.get("schema_version").and_then(Value::as_u64) != Some(1) {
        return Err("Unsupported native migration data version".into());
    }
    let source_values = source
        .get("values")
        .and_then(Value::as_object)
        .ok_or("Invalid native migration values")?;

    let mut values = Map::new();
    let mut language = None;
    for (key, max_bytes) in [
        ("clutchboard:lang", 16),
        ("clutchboard:recent", 2 * 1024 * 1024),
        ("clutchboard:seen", 4 * 1024 * 1024),
        ("clutchboard:chat-seen", 1024 * 1024),
    ] {
        let Some(raw) = source_values.get(key).and_then(Value::as_str) else {
            continue;
        };
        if raw.len() > max_bytes {
            continue;
        }

        if key == "clutchboard:lang" {
            if raw == "en" || raw == "tr" {
                language = Some(raw.to_owned());
                values.insert(key.to_owned(), Value::String(raw.to_owned()));
            }
            continue;
        }

        let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if parsed.is_object() {
            values.insert(key.to_owned(), parsed);
        }
    }

    if let Some(language) = language {
        let preferences_path = app_data_dir.join(PREFERENCES_FILE);
        let mut preferences = read_object(&preferences_path);
        let existing_language = preferences.get("language").and_then(Value::as_str);
        if existing_language != Some("en") && existing_language != Some("tr") {
            preferences.insert("language".into(), Value::String(language));
            write_json_atomic(&preferences_path, &Value::Object(preferences))?;
        }
    }

    let imported = serde_json::json!({
        "schema_version": 1,
        "values": Value::Object(values),
    });
    write_json_atomic(&imported_path, &imported)?;
    Ok(true)
}

fn read_object(path: &Path) -> Map<String, Value> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid native migration path")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(temp, path).map_err(|error| error.to_string())
}
