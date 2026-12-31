//! Atomic writes, and reading a config file without ever overwriting one that can't be read.

use serde_json::Value;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const READ_TRIES: u32 = 4;

/// Creates the parent folder, writes a temp file next to `path` and renames it over.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let io = |e: std::io::Error| e.to_string();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(name);
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(io)
}

/// `Ok(None)` only when there is no file; other errors are retried briefly.
pub fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                tries += 1;
                if tries == READ_TRIES {
                    return Err(format!("{}: {e}", path.display()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// A config that is a JSON object, and whether it may be written. A broken file is renamed to
/// `<name>.corrupt-<time>`; one that can't be read or renamed stays untouched this session.
pub(crate) fn read_config(path: &Path) -> (Value, bool) {
    let empty = || Value::Object(Default::default());
    let bytes = match read_existing(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return (empty(), true),
        Err(e) => {
            log::warn!("can't read {e}");
            return (empty(), false);
        }
    };
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if let Some(value) = serde_json::from_slice::<Value>(text).ok().filter(Value::is_object) {
        return (value, true);
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".corrupt-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()));
    let moved = std::fs::rename(path, path.with_file_name(name)).is_ok();
    log::warn!("unreadable {}", path.display());
    (empty(), moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_is_set_aside_and_locked_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        std::fs::write(&path, "{oops").unwrap();
        assert!(read_config(&path).1);
        let kept: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(kept.len() == 1 && kept[0].starts_with("c.json.corrupt-"), "{kept:?}");

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::write(&path, r#"{"a":1}"#).unwrap();
            let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            assert!(!read_config(&path).1, "not writable while unreadable");
            drop(held);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"a":1}"#);
        }
    }
}
