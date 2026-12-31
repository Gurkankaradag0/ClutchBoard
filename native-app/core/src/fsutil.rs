//! Small file helpers. Every write goes through a temp file and a rename, and a file that exists
//! but can't be read is never overwritten.

use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Files that could not be read this session.
static BLOCKED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
const READ_TRIES: u32 = 4;

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn block(path: &Path) {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(path.to_owned());
}

pub fn is_blocked(path: &Path) -> bool {
    BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|b| b.contains(path))
}

fn temp_path(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    path.with_file_name(name)
}

/// Creates the parent folder, writes a temp file next to `path` and renames it over.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if is_blocked(path) {
        return Err(std::io::Error::other("not written: the existing file could not be read"));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = temp_path(path);
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes).map_err(|e| e.to_string())
}

/// Strips a UTF-8 byte order mark (files edited in Notepad have one).
pub fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(without_bom(&std::fs::read(path).ok()?)).ok()
}

/// `Ok(None)` only when there is no file. Other errors (a scanner or backup tool holding it) are
/// retried briefly; if they last, writes to the file are refused for the rest of the session.
pub fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                tries += 1;
                if tries == READ_TRIES {
                    log::warn!("can't read {}: {e}; it stays untouched until the next start", path.display());
                    block(path);
                    return Err(e.to_string());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Renames a file that can't be parsed to `<name>.corrupt-<time>`; if that fails, writes to it
/// are refused.
pub fn set_aside(path: &Path, why: &str) {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".corrupt-{}", now_ms()));
    let kept = path.with_file_name(name);
    match std::fs::rename(path, &kept) {
        Ok(()) => log::warn!("unreadable {}: {why}; kept as {}", path.display(), kept.display()),
        Err(e) => {
            log::warn!("unreadable {}: {why}; can't set it aside: {e}", path.display());
            block(path);
        }
    }
}

/// For the app's own stores: `None` = use the default. See [`read_existing`] and [`set_aside`].
pub fn read_store<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = read_existing(path).ok()??;
    match serde_json::from_slice(without_bom(&bytes)) {
        Ok(v) => Some(v),
        Err(e) => {
            set_aside(path, &e.to_string());
            None
        }
    }
}
