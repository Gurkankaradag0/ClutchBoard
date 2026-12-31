//! One-time moves into the native layout:
//! - data folders named after the pre-0.4.1 identifier (port of the Tauri `migrate.rs`),
//! - WebView2 localStorage (React app) and the `native-*.json` files of 0.6.2, returned as
//!   localStorage-style key/value strings for the caller to store.
//!
//! The WebView folder is only removed by [`finish_webview_cleanup`], after the caller saved.

use crate::dirs::{APP_DIR, Dirs};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const OLD_IDS: [&str; 2] = ["com.ezentere.valotracker", "me.gurkankaradag.clutchboard"];
const ORIGINS: [&str; 3] = ["http://tauri.localhost", "https://tauri.localhost", "tauri://localhost"];
const KEYS: [&str; 4] = ["lang", "recent", "seen", "chat-seen"];
/// Written once the values are saved, so a failed cleanup never imports stale data again.
const MARKER: &str = "webview-imported";
const BACKUP: &str = "import-backup.json";
const OLD_FILES: [&str; 2] = ["native-migration.json", "native-imported.json"];
const MAX_VALUE: usize = 8 * 1024 * 1024;
const MEMORY_DB: &str = "db";

/// Moves old identifier folders. Run before anything opens the data folders.
/// Does nothing in a sandbox.
pub fn move_old_folders(dirs: &Dirs) {
    if dirs.sandboxed {
        return;
    }
    if let (Some(roaming), Some(local)) = (dirs.roaming.parent(), dirs.local.parent()) {
        move_folders(roaming, local);
    }
}

fn move_folders(roaming: &Path, local: &Path) {
    for id in OLD_IDS {
        let (old, new) = (roaming.join(id), roaming.join(APP_DIR));
        if old.is_dir() && !new.exists() {
            let _ = fs::rename(&old, &new);
        }

        // Local\ClutchBoard can already be the install folder, so entries move one by one.
        let old = local.join(id);
        let Ok(entries) = fs::read_dir(&old) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let group = if name == "EBWebView" { "WebView" } else { "Cache" };
            let target = local.join(APP_DIR).join(group).join(&name);
            if target.exists() {
                continue;
            }
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::rename(e.path(), &target);
        }
        // Only removed once empty.
        let _ = fs::remove_dir(&old);
    }
}

/// Result of [`import`]. Pass it to [`finish_webview_cleanup`] once `values` are saved.
#[derive(Debug, Default)]
pub struct Imported {
    /// The same keys as read from the old storage, before 0.6.2's files were merged in; kept in
    /// `import-backup.json`.
    pub raw: BTreeMap<String, String>,
    /// Full key (`clutchboard:lang`, `clutchboard:recent`, `clutchboard:seen`,
    /// `clutchboard:chat-seen`) to the stored string: `lang` is `tr`/`en`, the others are JSON.
    pub values: BTreeMap<String, String>,
}

fn webview(dirs: &Dirs) -> PathBuf {
    dirs.local.join("WebView")
}

/// Reads what earlier versions stored. Empty when there is nothing (or it was already taken).
/// An error leaves everything in place for the next start.
pub fn import(dirs: &Dirs) -> Result<Imported, String> {
    if dirs.roaming.join(MARKER).exists() {
        return Ok(Imported::default());
    }
    let leveldb = webview(dirs).join("EBWebView/Default/Local Storage/leveldb");
    let mut raw = if leveldb.is_dir() { read_leveldb(&leveldb)? } else { BTreeMap::new() };
    // The exporter file of 0.6.2 fills what the WebView storage no longer has.
    for file in OLD_FILES {
        // A file that exists but can't be read fails the import: cleanup would delete it.
        if let Some(stored) = read_json(&dirs.roaming.join(file))? {
            for (k, v) in stored["values"].as_object().into_iter().flatten() {
                let text = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                raw.entry(k.clone()).or_insert(text);
            }
        }
    }
    let raw = select(&raw);
    let mut values = raw.clone();
    apply_native(&dirs.roaming, &mut values)?;
    Ok(Imported { raw, values })
}

/// The allowlisted keys, with `valo-tracker:*` names as a fallback (src/lib/migrate.ts).
fn select(raw: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for name in KEYS {
        let key = format!("clutchboard:{name}");
        let Some(value) = raw.get(&key).or_else(|| raw.get(&format!("valo-tracker:{name}"))) else {
            continue;
        };
        let valid = value.len() <= MAX_VALUE && if name == "lang" { value == "tr" || value == "en" } else { serde_json::from_str::<Value>(value).is_ok_and(|v| v.is_object()) };
        if valid {
            out.insert(key, value.clone());
        }
    }
    out
}

/// What the 0.6.2 native app saved after the switch is newer than the WebView storage.
fn apply_native(roaming: &Path, values: &mut BTreeMap<String, String>) -> Result<(), String> {
    if let Some(native) = read_json(&roaming.join("native-recent.json"))? {
        merge_recent(&native, values);
    }
    let prefs = read_json(&roaming.join("native-preferences.json"))?;
    if let Some(lang @ ("tr" | "en")) = prefs.as_ref().and_then(|p| p["language"].as_str()) {
        values.insert("clutchboard:lang".into(), lang.into());
    }
    Ok(())
}

/// Union by puuid: 0.6.2's entry wins a conflict, a favorite of either side stays one, everyone
/// else is kept. An empty or unusable list changes nothing.
fn merge_recent(native: &Value, values: &mut BTreeMap<String, String>) {
    let puuid = |e: &Value| e["puuid"].as_str().filter(|p| !p.is_empty()).map(str::to_owned);
    let native: Vec<&Value> = native.as_array().into_iter().flatten().filter(|e| puuid(e).is_some()).collect();
    if native.is_empty() {
        return;
    }
    let stored: Option<Value> = values.get("clutchboard:recent").and_then(|v| serde_json::from_str(v).ok());
    let mut entries = stored.and_then(|s| s["state"]["entries"].as_array().cloned()).unwrap_or_default();
    for new in native {
        match entries.iter_mut().find(|old| puuid(old) == puuid(new)) {
            Some(old) => {
                let favorite = old["favorite"] == true || new["favorite"] == true;
                *old = new.clone();
                old["favorite"] = favorite.into();
            }
            None => entries.push(new.clone()),
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e["at"].as_u64().unwrap_or(0)));
    let recent = json!({ "state": { "entries": entries }, "version": 1 });
    values.insert("clutchboard:recent".into(), recent.to_string());
}

/// `Ok(None)`: no file, or not JSON. An error: it exists and can't be read.
fn read_json(path: &Path) -> Result<Option<Value>, String> {
    Ok(crate::files::read_existing(path)?.and_then(|b| serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()))
}

/// Reads an in-memory copy: opening a LevelDB rewrites it, and the source stays untouched.
fn read_leveldb(source: &Path) -> Result<BTreeMap<String, String>, String> {
    use rusty_leveldb::{DB, LdbIterator};
    let fail = |e: rusty_leveldb::Status| format!("read WebView storage: {e}");
    let io = |e: std::io::Error| format!("copy WebView storage: {e}");
    let mut options = rusty_leveldb::in_memory();
    options.create_if_missing = false;
    for entry in fs::read_dir(source).map_err(io)? {
        let entry = entry.map_err(io)?;
        // LOCK may be held by a running WebView and is recreated on open.
        if entry.file_name() == "LOCK" || !entry.file_type().map_err(io)?.is_file() {
            continue;
        }
        let bytes = fs::read(entry.path()).map_err(io)?;
        let copy = Path::new(MEMORY_DB).join(entry.file_name());
        options.env.open_writable_file(&copy).map_err(fail)?.write_all(&bytes).map_err(io)?;
    }
    let mut db = DB::open(MEMORY_DB, options).map_err(fail)?;
    let mut iter = db.new_iter().map_err(fail)?;
    // With the same key under several origins, the order of ORIGINS is the preference.
    let mut found: BTreeMap<(usize, String), String> = BTreeMap::new();
    while let Some((key, value)) = iter.next() {
        if let Some((origin, name)) = parse_key(&key)
            && let Some(text) = decode(&value)
        {
            found.insert((origin, name), text);
        }
    }
    let mut out = BTreeMap::new();
    for ((_, name), value) in found {
        out.entry(name).or_insert(value);
    }
    Ok(out)
}

/// `_<origin>\0<encoded key>` to (origin index, key).
fn parse_key(key: &[u8]) -> Option<(usize, String)> {
    let rest = key.strip_prefix(b"_")?;
    let split = rest.iter().position(|b| *b == 0)?;
    let origin = ORIGINS.iter().position(|o| o.as_bytes() == &rest[..split])?;
    Some((origin, decode(&rest[split + 1..])?))
}

/// Chromium's string encoding: a format byte, then UTF-16LE (0) or Latin-1 (1).
fn decode(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, rest) if rest.len() % 2 == 0 => {
            let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16(&units).ok()
        }
        (1, rest) => Some(rest.iter().map(|&b| char::from(b)).collect()),
        _ => None,
    }
}

/// Call after `imported.values` were saved (or when there were none): removes the WebView folder
/// and the 0.6.2 migration files. A failure is retried by calling again next start.
pub fn finish_webview_cleanup(dirs: &Dirs, imported: &Imported) -> Result<(), String> {
    // A copy of what was taken over, before anything is removed.
    if !imported.raw.is_empty() {
        let backup = json!({ "values": imported.raw });
        crate::files::write_atomic(&dirs.roaming.join(BACKUP), backup.to_string().as_bytes())?;
    }
    // The marker comes next: from here on nothing old is read again.
    crate::files::write_atomic(&dirs.roaming.join(MARKER), b"1")?;
    remove_webview(dirs)?;
    for file in OLD_FILES {
        match fs::remove_file(dirs.roaming.join(file)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// Removes exactly `<local>/WebView`, never through a junction or symlink.
fn remove_webview(dirs: &Dirs) -> Result<(), String> {
    let dir = webview(dirs);
    let meta = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    if is_link(&meta) || !meta.is_dir() {
        return Err("WebView folder is a link or not a folder; left alone".into());
    }
    let real = fs::canonicalize(&dir).map_err(|e| e.to_string())?;
    let expected = fs::canonicalize(&dirs.local).map_err(|e| e.to_string())?.join("WebView");
    if real != expected {
        return Err("WebView folder resolves elsewhere; left alone".into());
    }
    // std's remove_dir_all removes links inside without following them.
    fs::remove_dir_all(&real).map_err(|e| e.to_string())
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> (tempfile::TempDir, Dirs) {
        let home = tempfile::tempdir().unwrap();
        let dirs = Dirs::under(home.path());
        fs::create_dir_all(&dirs.roaming).unwrap();
        fs::create_dir_all(&dirs.local).unwrap();
        (home, dirs)
    }

    fn utf16(text: &str) -> Vec<u8> {
        std::iter::once(0).chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()
    }

    fn latin1(text: &str) -> Vec<u8> {
        std::iter::once(1).chain(text.bytes()).collect()
    }

    fn write_db(dirs: &Dirs, entries: &[(&str, &str, Vec<u8>)]) {
        use std::io::Read;
        let options = rusty_leveldb::in_memory();
        let env = options.env.clone();
        let mut db = rusty_leveldb::DB::open(MEMORY_DB, options).unwrap();
        for (origin, key, value) in entries {
            let mut full = format!("_{origin}\0").into_bytes();
            full.extend(latin1(key));
            db.put(&full, value).unwrap();
        }
        db.close().unwrap();
        let path = webview(dirs).join("EBWebView/Default/Local Storage/leveldb");
        fs::create_dir_all(&path).unwrap();
        for child in env.children(Path::new(MEMORY_DB)).unwrap() {
            let mut bytes = Vec::new();
            let file = Path::new(MEMORY_DB).join(&child);
            env.open_sequential_file(&file).unwrap().read_to_end(&mut bytes).unwrap();
            fs::write(path.join(child), bytes).unwrap();
        }
    }

    #[test]
    fn imports_allowlisted_keys_then_cleans() {
        let (_home, dirs) = sandbox();
        write_db(
            &dirs,
            &[
                ("http://tauri.localhost", "clutchboard:lang", latin1("tr")),
                ("http://tauri.localhost", "clutchboard:chat-seen", utf16("{\"ş\":1}")),
                ("http://tauri.localhost", "valo-tracker:recent", latin1("{\"a\":2}")),
                ("http://tauri.localhost", "clutchboard:players", latin1("{}")),
                ("http://localhost:1420", "clutchboard:seen", latin1("{}")),
            ],
        );
        fs::write(dirs.roaming.join("native-migration.json"), "{}").unwrap();
        let imported = import(&dirs).unwrap();
        assert_eq!(imported.values.len(), 3);
        assert_eq!(imported.values["clutchboard:lang"], "tr");
        assert_eq!(imported.values["clutchboard:chat-seen"], "{\"ş\":1}");
        assert_eq!(imported.values["clutchboard:recent"], "{\"a\":2}");
        assert!(webview(&dirs).exists(), "nothing is removed before the caller saved");

        finish_webview_cleanup(&dirs, &imported).unwrap();
        assert!(!webview(&dirs).exists());
        assert!(!dirs.roaming.join("native-migration.json").exists());
        let backup: Value = serde_json::from_slice(&fs::read(dirs.roaming.join(BACKUP)).unwrap()).unwrap();
        assert_eq!(backup["values"]["clutchboard:lang"], "tr");
        assert_eq!(backup["values"].as_object().unwrap().len(), 3, "allowlisted keys only");
        assert!(import(&dirs).unwrap().values.is_empty());
    }

    #[test]
    fn newer_native_files_win() {
        let (_home, dirs) = sandbox();
        write_db(&dirs, &[("tauri://localhost", "clutchboard:lang", latin1("tr"))]);
        fs::write(dirs.roaming.join("native-preferences.json"), r#"{"language":"en"}"#).unwrap();
        fs::write(dirs.roaming.join("native-recent.json"), r#"[{"puuid":"p"}]"#).unwrap();
        let values = import(&dirs).unwrap().values;
        assert_eq!(values["clutchboard:lang"], "en");
        assert!(values["clutchboard:recent"].contains(r#""puuid":"p""#));
    }

    fn recent_after(dirs: &Dirs, native: &str) -> Vec<(String, u64, bool)> {
        let stored = r#"{"state":{"entries":[{"puuid":"a","at":1,"favorite":true},{"puuid":"b","at":2,"favorite":false}]},"version":1}"#;
        write_db(dirs, &[("tauri://localhost", "clutchboard:recent", latin1(stored))]);
        fs::write(dirs.roaming.join("native-recent.json"), native).unwrap();
        let recent: Value = serde_json::from_str(&import(dirs).unwrap().values["clutchboard:recent"]).unwrap();
        recent["state"]["entries"].as_array().unwrap().iter().map(|e| (e["puuid"].as_str().unwrap().to_owned(), e["at"].as_u64().unwrap(), e["favorite"] == true)).collect()
    }

    #[test]
    fn an_empty_or_invalid_native_list_replaces_nothing() {
        for native in ["[]", "{broken", r#"{"a":1}"#, r#"[{"name":"no puuid"}]"#] {
            let (_home, dirs) = sandbox();
            assert_eq!(recent_after(&dirs, native), [("a".into(), 1, true), ("b".into(), 2, false)], "{native}");
        }
    }

    #[test]
    fn a_partial_native_list_is_merged() {
        let (_home, dirs) = sandbox();
        let merged = recent_after(&dirs, r#"[{"puuid":"a","at":9,"favorite":false},{"puuid":"c","at":5,"favorite":false}]"#);
        assert_eq!(merged, [("a".into(), 9, true), ("c".into(), 5, false), ("b".into(), 2, false)]);
    }

    #[test]
    fn broken_storage_keeps_the_folder() {
        let (_home, dirs) = sandbox();
        let path = webview(&dirs).join("EBWebView/Default/Local Storage/leveldb");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("CURRENT"), "MANIFEST-000009\n").unwrap();
        assert!(import(&dirs).is_err());
        assert!(path.exists());
    }

    #[test]
    fn nothing_to_do() {
        let (_home, dirs) = sandbox();
        let imported = import(&dirs).unwrap();
        finish_webview_cleanup(&dirs, &imported).unwrap();
        assert!(dirs.roaming.join(MARKER).exists());
    }

    #[cfg(windows)]
    #[test]
    fn junction_is_not_followed() {
        let (home, dirs) = sandbox();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("keep"), "1").unwrap();
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(webview(&dirs)).arg(&elsewhere).output().unwrap().status.success();
        assert!(ok);
        assert!(remove_webview(&dirs).is_err());
        assert!(elsewhere.join("keep").exists());
    }

    #[test]
    fn moves_old_layout() {
        let home = tempfile::tempdir().unwrap();
        let (roaming, local) = (home.path().join("R"), home.path().join("L"));
        let old = OLD_IDS[0];
        fs::create_dir_all(roaming.join(old).join("archive")).unwrap();
        fs::create_dir_all(local.join(old).join("EBWebView")).unwrap();
        fs::create_dir_all(local.join(old).join("henrik")).unwrap();
        fs::create_dir_all(local.join(APP_DIR)).unwrap();
        fs::write(local.join(APP_DIR).join("clutchboard.exe"), "").unwrap();

        move_folders(&roaming, &local);

        assert!(roaming.join(APP_DIR).join("archive").is_dir());
        assert!(local.join(APP_DIR).join("WebView/EBWebView").is_dir());
        assert!(local.join(APP_DIR).join("Cache/henrik").is_dir());
        assert!(local.join(APP_DIR).join("clutchboard.exe").is_file());
        assert!(!roaming.join(old).exists() && !local.join(old).exists());
    }

    /// Set CLUTCHBOARD_TEST_HOME to a throwaway copy of real data.
    #[test]
    #[ignore = "needs a copy of real data"]
    fn real_copy() {
        let home = std::env::var("CLUTCHBOARD_TEST_HOME").unwrap();
        let dirs = Dirs::under(Path::new(&home));
        let leveldb = webview(&dirs).join("EBWebView/Default/Local Storage/leveldb");
        let raw = read_leveldb(&leveldb).unwrap();
        for (k, v) in &raw {
            println!("storage key {k}: {} bytes", v.len());
        }
        let imported = import(&dirs).unwrap();
        for (k, v) in &imported.values {
            println!("imported {k}: {} bytes", v.len());
        }
        assert!(!imported.values.is_empty());
        finish_webview_cleanup(&dirs, &imported).unwrap();
        assert!(!webview(&dirs).exists());
    }
}
