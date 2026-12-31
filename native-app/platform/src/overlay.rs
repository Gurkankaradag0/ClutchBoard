//! In-game panels: the `overlay.json` config and the Win32 calls that keep panels from taking
//! the game's focus. Window handles are `isize` HWNDs.

use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Panels with a hotkey, and their default.
pub const PANELS: [(&str, &str); 2] = [("live", "ctrl+shift+KeyL"), ("friends", "ctrl+shift+KeyF")];
pub const DEFAULT_OPACITY: f64 = 0.85;

/// Per-player windows: `chat-<puuid>`, `career-<puuid>`, `inventory-<puuid>`.
pub fn player_window(id: &str) -> Option<&'static str> {
    ["chat-", "career-", "inventory-"].into_iter().find(|prefix| id.strip_prefix(prefix).is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')))
}

/// Saved outer position and inner size, physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// `overlay.json`: `{"panels":{"<id>":{"hotkey","opacity","bounds":{x,y,w,h}}}}`.
/// Unknown fields are kept.
#[derive(Debug)]
pub struct OverlayConfig {
    path: PathBuf,
    value: Value,
    /// False while the existing file can't be read.
    writable: bool,
}

impl OverlayConfig {
    pub fn load(path: PathBuf) -> Self {
        let (mut value, writable) = crate::files::read_config(&path);
        if !value["panels"].is_object() {
            value["panels"] = Value::Object(Map::new());
        }
        for (id, key) in PANELS {
            let panel = &mut value["panels"][id];
            if !panel.is_object() {
                *panel = json!({});
            }
            // A stored null means the user removed the hotkey.
            if panel.get("hotkey").is_none() {
                panel["hotkey"] = json!(key);
            }
            if !panel["opacity"].is_number() {
                panel["opacity"] = json!(DEFAULT_OPACITY);
            }
        }
        Self { path, value, writable }
    }

    /// What [`OverlayConfig::write`] would put on disk. The setters only change memory: take this
    /// under the config's lock and write it outside, off the UI thread. `None` = don't write.
    pub fn contents(&self) -> Option<(PathBuf, String)> {
        self.writable.then(|| (self.path.clone(), self.value.to_string()))
    }

    pub fn write(&self) -> Result<(), String> {
        match self.contents() {
            Some((path, text)) => crate::files::write_atomic(&path, text.as_bytes()),
            None => Err("overlay.json could not be read; not overwritten".into()),
        }
    }

    pub fn hotkey(&self, id: &str) -> Option<&str> {
        self.value["panels"][id]["hotkey"].as_str()
    }

    /// `(panel id, hotkey)` for [`crate::hotkeys::Hotkeys::register`].
    pub fn bindings(&self) -> Vec<(String, String)> {
        PANELS.iter().filter_map(|(id, _)| Some(((*id).to_string(), self.hotkey(id)?.to_string()))).collect()
    }

    /// Stores a panel's hotkey (`None` removes it). Re-register `bindings()` afterwards.
    pub fn set_hotkey(&mut self, id: &str, hotkey: Option<&str>) -> Result<(), String> {
        if !PANELS.iter().any(|p| p.0 == id) {
            return Err("unknown panel".into());
        }
        if let Some(text) = hotkey {
            crate::hotkeys::parse(text)?;
        }
        self.value["panels"][id]["hotkey"] = hotkey.map_or(Value::Null, Value::from);
        Ok(())
    }

    pub fn opacity(&self, id: &str) -> f64 {
        self.value["panels"][id]["opacity"].as_f64().unwrap_or(DEFAULT_OPACITY).clamp(0.2, 1.0)
    }

    pub fn set_opacity(&mut self, id: &str, opacity: f64) {
        self.value["panels"][id]["opacity"] = json!(opacity.clamp(0.2, 1.0));
    }

    /// Saved bounds, unless they come from a maximized window (negative corner) or are smaller
    /// than `min` (physical pixels).
    pub fn bounds(&self, id: &str, min: (f64, f64)) -> Option<Bounds> {
        let b = &self.value["panels"][id]["bounds"];
        let bounds = Bounds { x: i32::try_from(b["x"].as_i64()?).ok()?, y: i32::try_from(b["y"].as_i64()?).ok()?, w: u32::try_from(b["w"].as_u64()?).ok()?, h: u32::try_from(b["h"].as_u64()?).ok()? };
        let valid = !(bounds.x < 0 && bounds.y < 0) && f64::from(bounds.w) >= min.0 && f64::from(bounds.h) >= min.1;
        valid.then_some(bounds)
    }

    /// True when the bounds changed (and want saving).
    pub fn set_bounds(&mut self, id: &str, b: Bounds) -> bool {
        let next = json!({ "x": b.x, "y": b.y, "w": b.w, "h": b.h });
        let changed = self.value["panels"][id]["bounds"] != next;
        if changed {
            self.value["panels"][id]["bounds"] = next;
        }
        changed
    }
}

fn hwnd(handle: isize) -> HWND {
    handle as HWND
}

/// No taskbar button, always on top, no maximize/minimize; `focusable = false` also keeps
/// clicks from activating the window. Apply again after anything that rewrites the style.
pub fn apply_styles(window: isize, focusable: bool) {
    // SAFETY: plain style calls; an invalid handle only makes them fail.
    unsafe {
        let w = hwnd(window);
        let mut ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
        ex = (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        ex = if focusable { ex & !WS_EX_NOACTIVATE } else { ex | WS_EX_NOACTIVATE };
        SetWindowLongPtrW(w, GWL_EXSTYLE, ex as isize);
        let style = GetWindowLongPtrW(w, GWL_STYLE) as u32 & !(WS_MAXIMIZEBOX | WS_MINIMIZEBOX);
        SetWindowLongPtrW(w, GWL_STYLE, style as isize);
        SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

/// Whether [`apply_styles`] still holds (a toolkit may rewrite the style).
pub fn styles_applied(window: isize, focusable: bool) -> bool {
    // SAFETY: plain style reads.
    let ex = unsafe { GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) } as u32;
    ex & WS_EX_TOOLWINDOW != 0 && ex & WS_EX_APPWINDOW == 0 && ex & WS_EX_TOPMOST != 0 && (ex & WS_EX_NOACTIVATE == 0) == focusable
}

/// Shows without activating, so the game keeps the focus.
pub fn show_no_activate(window: isize) {
    // SAFETY: as above.
    unsafe { ShowWindow(hwnd(window), SW_SHOWNOACTIVATE) };
}

pub fn hide(window: isize) {
    // SAFETY: as above.
    unsafe { ShowWindow(hwnd(window), SW_HIDE) };
}

/// Asks Windows: toolkits do not know about windows shown with [`show_no_activate`].
pub fn is_visible(window: isize) -> bool {
    // SAFETY: as above.
    unsafe { IsWindowVisible(hwnd(window)) != 0 }
}

/// Brings the app's own window up (restore if minimized) and focuses it.
pub fn focus_window(window: isize) {
    // SAFETY: as above.
    unsafe {
        let w = hwnd(window);
        ShowWindow(w, if IsIconic(w) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(w);
    }
}

/// Lets the running copy take the focus when this process was started by the user.
pub fn allow_foreground() {
    // SAFETY: no preconditions.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Last foreground window of another process (the game).
static OUTSIDE: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
    OUTSIDE.store(window as isize, Ordering::Relaxed);
}

/// Tracks the foreground window of other processes on its own thread. Call once.
/// Out of context: nothing is loaded into other processes.
pub fn watch_foreground() {
    let _ = std::thread::Builder::new().name("foreground".into()).spawn(|| {
        // SAFETY: the hook calls back on this thread while its message loop runs.
        unsafe {
            OUTSIDE.store(GetForegroundWindow() as isize, Ordering::Relaxed);
            let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, std::ptr::null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            if hook.is_null() {
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
            }
        }
    });
}

/// Gives the focus back to the game after typing, if one of `own` windows has it.
pub fn release_focus(own: &[isize]) {
    let outside = OUTSIDE.load(Ordering::Relaxed);
    // SAFETY: no preconditions; a stale handle only makes the call fail.
    unsafe {
        if outside != 0 && own.contains(&(GetForegroundWindow() as isize)) {
            SetForegroundWindow(hwnd(outside));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_fields_and_chat_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlay.json");
        std::fs::write(&path, r#"{"extra":true,"panels":{"live":{"hotkey":null,"note":"x","bounds":{"x":-8,"y":-8,"w":1920,"h":1032}},"chat-a":{"bounds":{"x":1,"y":2,"w":340,"h":420}}}}"#).unwrap();
        let mut config = OverlayConfig::load(path.clone());
        assert_eq!(config.hotkey("live"), None, "a removed hotkey stays removed");
        assert_eq!(config.bindings(), [("friends".into(), "ctrl+shift+KeyF".into())]);
        assert_eq!(config.bounds("live", (10.0, 10.0)), None, "maximized bounds are skipped");
        assert_eq!(config.bounds("chat-a", (260.0, 240.0)).map(|b| b.w), Some(340));
        assert_eq!(config.bounds("chat-a", (400.0, 240.0)), None);
        assert!(config.set_hotkey("live", Some("KeyL")).is_err());
        assert!(config.set_hotkey("nope", None).is_err());
        config.set_opacity("live", 5.0);
        config.write().unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["extra"], true);
        assert_eq!(saved["panels"]["live"]["note"], "x");
        assert_eq!(saved["panels"]["live"]["opacity"], 1.0);
    }

    #[test]
    fn player_windows() {
        assert_eq!(player_window("chat-ab-1"), Some("chat-"));
        assert_eq!(player_window("chat-"), None);
        assert_eq!(player_window("chat-../x"), None);
        assert_eq!(player_window("live"), None);
    }
}
