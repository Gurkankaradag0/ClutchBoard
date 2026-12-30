use serde_json::{json, Value};
use std::path::Path;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "ClutchBoard";
const LOGIN_ARG: &str = "--autostart";

pub fn launched_at_login() -> bool {
    std::env::args().any(|arg| arg == LOGIN_ARG)
}

pub fn initialize(app_data_dir: &Path) -> bool {
    let path = app_data_dir.join("startup.json");
    let mut prefs = read(&path);
    if prefs.get("autostart").is_none() {
        prefs["autostart"] = json!(true);
        prefs["closeToTray"] = json!(false);
        let _ = write(&path, &prefs);
    }
    let enabled = prefs["autostart"].as_bool().unwrap_or(true);
    let _ = set_run(enabled);
    enabled
}

pub fn set_enabled(app_data_dir: &Path, enabled: bool) -> Result<(), String> {
    set_run(enabled)?;
    let path = app_data_dir.join("startup.json");
    let mut prefs = read(&path);
    prefs["autostart"] = json!(enabled);
    write(&path, &prefs)
}

pub fn close_to_tray(app_data_dir: &Path) -> bool {
    read(&app_data_dir.join("startup.json"))["closeToTray"]
        .as_bool()
        .unwrap_or(true)
}

pub fn set_close_to_tray(app_data_dir: &Path, enabled: bool) -> Result<(), String> {
    let path = app_data_dir.join("startup.json");
    let mut prefs = read(&path);
    prefs["closeToTray"] = json!(enabled);
    write(&path, &prefs)
}

fn read(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| json!({}))
}

fn write(path: &Path, value: &Value) -> Result<(), String> {
    let parent = path.parent().ok_or("invalid startup preferences path")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(
        &temp,
        serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    std::fs::rename(temp, path).map_err(|error| error.to_string())
}

#[cfg(windows)]
fn set_run(enabled: bool) -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN_KEY)
        .map_err(|error| error.to_string())?;
    if enabled {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        key.set_value(RUN_NAME, &format!("\"{}\" {LOGIN_ARG}", exe.display()))
            .map_err(|error| error.to_string())
    } else {
        match key.delete_value(RUN_NAME) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
fn set_run(_enabled: bool) -> Result<(), String> {
    Ok(())
}
