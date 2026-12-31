//! Start with Windows and the close button: `startup.json` and the HKCU Run value.

use crate::dirs::Dirs;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Also removed by the uninstaller.
pub const RUN_NAME: &str = "ClutchBoard";
/// Passed by the Run entry.
pub const LOGIN_ARG: &str = "--autostart";

pub fn launched_at_login() -> bool {
    std::env::args().any(|a| a == LOGIN_ARG)
}

/// The running exe when it is an installed copy (the uninstaller lies beside it) and the run is
/// not sandboxed. Dev and portable copies never touch the registry or update themselves.
pub fn installed_exe() -> Option<PathBuf> {
    if crate::dirs::sandboxed() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    is_installed(&exe).then_some(exe)
}

fn is_installed(exe: &Path) -> bool {
    exe.with_file_name("uninstall.exe").is_file()
}

/// `startup.json`: `autostart` and `closeToTray`, both on by default.
#[derive(Clone, Debug)]
pub struct Prefs {
    path: PathBuf,
    /// The file's content; reads never touch the disk.
    value: Arc<Mutex<Value>>,
    /// Keeps writes in order.
    writing: Arc<Mutex<()>>,
    /// False while the existing file can't be read.
    writable: bool,
}

impl Prefs {
    /// Creates the file with the defaults on the first start.
    pub fn load(dirs: &Dirs) -> Self {
        let path = dirs.roaming.join("startup.json");
        let missing = matches!(path.try_exists(), Ok(false));
        let (value, writable) = crate::files::read_config(&path);
        let prefs = Self { path, value: Arc::new(Mutex::new(value)), writing: Default::default(), writable };
        if missing {
            prefs.put("autostart", true);
            prefs.put("closeToTray", true);
            let _ = prefs.save();
        }
        prefs
    }

    fn value(&self) -> MutexGuard<'_, Value> {
        self.value.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, name: &str) -> bool {
        self.value()[name].as_bool().unwrap_or(true)
    }

    fn put(&self, name: &str, on: bool) {
        self.value()[name] = json!(on);
    }

    /// Writes the file (IO: off the UI thread).
    pub fn save(&self) -> Result<(), String> {
        if !self.writable {
            return Err("startup.json could not be read; not overwritten".into());
        }
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let text = self.value().to_string();
        crate::files::write_atomic(&self.path, text.as_bytes())
    }

    pub fn autostart(&self) -> bool {
        self.get("autostart")
    }

    pub fn close_to_tray(&self) -> bool {
        self.get("closeToTray")
    }

    /// Takes effect at once; follow with [`Prefs::save`] and [`Prefs::sync_run_entry`].
    pub fn put_autostart(&self, on: bool) {
        self.put("autostart", on);
    }

    /// Takes effect at once; follow with [`Prefs::save`].
    pub fn put_close_to_tray(&self, on: bool) {
        self.put("closeToTray", on);
    }

    /// Call at every start: the entry follows the install folder. Nothing happens unless this is
    /// an installed copy.
    pub fn sync_run_entry(&self) -> Result<(), String> {
        let Some(exe) = installed_exe() else {
            return Ok(());
        };
        write_run(RUN_KEY, self.autostart().then_some(exe.as_path()))
    }
}

/// How the main window starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartWindow {
    Shown,
    /// Only the tray icon.
    Hidden,
    Minimized,
}

pub fn start_window(at_login: bool, close_to_tray: bool) -> StartWindow {
    match (at_login, close_to_tray) {
        (false, _) => StartWindow::Shown,
        (true, true) => StartWindow::Hidden,
        (true, false) => StartWindow::Minimized,
    }
}

fn write_run(key: &str, exe: Option<&Path>) -> Result<(), String> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key).map_err(|e| e.to_string())?;
    match exe {
        Some(exe) => key.set_value(RUN_NAME, &format!("\"{}\" {LOGIN_ARG}", exe.display())).map_err(|e| e.to_string()),
        None => match key.delete_value(RUN_NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_unknown_fields() {
        let home = tempfile::tempdir().unwrap();
        let dirs = Dirs::under(home.path());
        let prefs = Prefs::load(&dirs);
        assert!(prefs.autostart() && prefs.close_to_tray());
        std::fs::write(&prefs.path, r#"{"closeToTray":false,"future":1}"#).unwrap();
        let prefs = Prefs::load(&dirs);
        assert!(prefs.autostart() && !prefs.close_to_tray());
        prefs.put_close_to_tray(true);
        prefs.save().unwrap();
        assert!(Prefs::load(&dirs).close_to_tray());
        assert_eq!(prefs.value()["future"], 1);
    }

    #[test]
    fn installed_means_uninstaller_beside() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("clutchboard.exe");
        assert!(!is_installed(&exe));
        std::fs::write(dir.path().join("uninstall.exe"), "").unwrap();
        assert!(is_installed(&exe));
    }

    #[test]
    fn run_value_in_a_test_key() {
        let key = format!(r"Software\ClutchBoardTest\Run-{}", std::process::id());
        let exe = Path::new(r"C:\Some Dir\clutchboard.exe");
        write_run(&key, Some(exe)).unwrap();
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let value: String = hkcu.open_subkey(&key).unwrap().get_value(RUN_NAME).unwrap();
        assert_eq!(value, r#""C:\Some Dir\clutchboard.exe" --autostart"#);
        write_run(&key, None).unwrap();
        write_run(&key, None).unwrap();
        hkcu.delete_subkey_all(&key).unwrap();
        let _ = hkcu.delete_subkey(r"Software\ClutchBoardTest");
    }

    #[test]
    fn start_modes() {
        assert_eq!(start_window(false, true), StartWindow::Shown);
        assert_eq!(start_window(true, true), StartWindow::Hidden);
        assert_eq!(start_window(true, false), StartWindow::Minimized);
    }
}
