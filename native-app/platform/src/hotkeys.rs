//! Global panel hotkeys with `RegisterHotKey` (no keyboard hook), on their own thread.
//! Format as in `overlay.json`: `ctrl+shift+KeyL` (`KeyboardEvent.code` names).

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    /// `MOD_*` bits.
    pub modifiers: u32,
    /// Virtual-key code.
    pub key: u32,
}

/// Parses `ctrl+shift+KeyL`. Ctrl or Alt is required, so a game key (or Shift+letter in chat)
/// is never taken.
pub fn parse(text: &str) -> Result<Hotkey, String> {
    let mut modifiers = 0;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => modifiers |= MOD_CONTROL,
            "alt" | "option" => modifiers |= MOD_ALT,
            "shift" => modifiers |= MOD_SHIFT,
            "super" | "meta" | "cmd" | "command" => modifiers |= MOD_WIN,
            code if key.is_none() => {
                key = Some(virtual_key(code).ok_or_else(|| format!("unknown key: {part}"))?);
            }
            _ => return Err("more than one key".into()),
        }
    }
    if modifiers & (MOD_CONTROL | MOD_ALT) == 0 {
        return Err("needs Ctrl or Alt".into());
    }
    let key = key.ok_or("no key")?;
    Ok(Hotkey { modifiers, key })
}

/// Lower-cased `KeyboardEvent.code` (or a bare letter/digit) to a virtual-key code.
fn virtual_key(code: &str) -> Option<u32> {
    let single = |s: &str| (s.len() == 1).then(|| s.as_bytes()[0]);
    if let Some(c) = code.strip_prefix("key").and_then(single).or_else(|| single(code))
        && c.is_ascii_alphabetic()
    {
        return Some(u32::from(c.to_ascii_uppercase()));
    }
    if let Some(d) = code.strip_prefix("digit").and_then(single).or_else(|| single(code))
        && d.is_ascii_digit()
    {
        return Some(u32::from(d));
    }
    if let Some(n) = code.strip_prefix("numpad") {
        if let Some(d) = single(n).filter(u8::is_ascii_digit) {
            return Some(0x60 + u32::from(d - b'0'));
        }
        return match n {
            "multiply" => Some(0x6A),
            "add" => Some(0x6B),
            "subtract" => Some(0x6D),
            "decimal" => Some(0x6E),
            "divide" => Some(0x6F),
            "enter" => Some(0x0D),
            _ => None,
        };
    }
    if let Some(n) = code.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then(|| 0x70 + n - 1);
    }
    Some(match code {
        "space" => 0x20,
        "enter" => 0x0D,
        "tab" => 0x09,
        "escape" => 0x1B,
        "backspace" => 0x08,
        "delete" => 0x2E,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "arrowleft" | "left" => 0x25,
        "arrowup" | "up" => 0x26,
        "arrowright" | "right" => 0x27,
        "arrowdown" | "down" => 0x28,
        "capslock" => 0x14,
        "pause" => 0x13,
        "printscreen" => 0x2C,
        "scrolllock" => 0x91,
        "numlock" => 0x90,
        "semicolon" => 0xBA,
        "equal" => 0xBB,
        "comma" => 0xBC,
        "minus" => 0xBD,
        "period" => 0xBE,
        "slash" => 0xBF,
        "backquote" => 0xC0,
        "bracketleft" => 0xDB,
        "backslash" => 0xDC,
        "bracketright" => 0xDD,
        "quote" => 0xDE,
        "intlbackslash" => 0xE2,
        _ => return None,
    })
}

struct Request {
    bindings: Vec<(String, String)>,
    reply: Sender<Vec<String>>,
}

/// Owns the registered hotkeys; dropping it releases them.
#[derive(Debug)]
pub struct Hotkeys {
    requests: Sender<Request>,
    thread: u32,
}

impl Hotkeys {
    /// `on_press` gets the panel id, on the hotkey thread.
    /// `None` in a sandbox (`CLUTCHBOARD_HOME`, unless `CLUTCHBOARD_TEST_HOTKEYS` is set) or if the
    /// thread does not start.
    pub fn spawn(on_press: impl Fn(&str) + Send + 'static) -> Option<Self> {
        if crate::dirs::sandboxed() && std::env::var_os("CLUTCHBOARD_TEST_HOTKEYS").is_none() {
            return None;
        }
        Self::start(on_press)
    }

    fn start(on_press: impl Fn(&str) + Send + 'static) -> Option<Self> {
        let (requests, pending) = channel();
        let (ready, started) = channel();
        std::thread::Builder::new().name("hotkeys".into()).spawn(move || serve(&pending, &ready, on_press)).ok()?;
        let thread = started.recv_timeout(Duration::from_secs(5)).ok()?;
        Some(Self { requests, thread })
    }

    /// Replaces every binding with `(panel id, hotkey)`. Returns the hotkey strings that are
    /// invalid or taken by another program.
    pub fn register(&self, bindings: Vec<(String, String)>) -> Vec<String> {
        let all: Vec<String> = bindings.iter().map(|b| b.1.clone()).collect();
        let (reply, answer) = channel();
        if self.requests.send(Request { bindings, reply }).is_err() {
            return all;
        }
        // SAFETY: posting to a thread id is valid even if the thread ended.
        unsafe { PostThreadMessageW(self.thread, WM_APP, 0, 0) };
        answer.recv_timeout(Duration::from_secs(5)).unwrap_or(all)
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

fn serve(pending: &Receiver<Request>, ready: &Sender<u32>, on_press: impl Fn(&str)) {
    // SAFETY: MSG is plain data, all-zero is valid.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: creates this thread's message queue before anyone posts to it.
    unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    // SAFETY: no preconditions.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    let mut ids: Vec<String> = Vec::new();
    let mut registered = 0;
    // SAFETY: `msg` is a valid MSG for this thread's queue.
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        if msg.message == WM_HOTKEY {
            if let Some(id) = ids.get(msg.wParam) {
                on_press(id);
            }
            continue;
        }
        for request in pending.try_iter() {
            unregister(registered);
            registered = request.bindings.len();
            ids.clear();
            let mut failed = Vec::new();
            for (index, (id, text)) in request.bindings.into_iter().enumerate() {
                ids.push(id);
                let ok = parse(&text).is_ok_and(|h| {
                    // SAFETY: no window; the hotkey belongs to this thread.
                    unsafe { RegisterHotKey(std::ptr::null_mut(), index as i32, h.modifiers | MOD_NOREPEAT, h.key) != 0 }
                });
                if !ok {
                    failed.push(text);
                }
            }
            let _ = request.reply.send(failed);
        }
    }
    unregister(registered);
}

fn unregister(count: usize) {
    for index in 0..count {
        // SAFETY: unregistering an id that failed to register only returns an error.
        unsafe { UnregisterHotKey(std::ptr::null_mut(), index as i32) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stored_format() {
        let hotkey = parse("ctrl+shift+KeyL").unwrap();
        assert_eq!(hotkey.modifiers, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(hotkey.key, u32::from(b'L'));
        assert_eq!(parse("alt+Digit1").unwrap().key, u32::from(b'1'));
        assert_eq!(parse("Ctrl+F5").unwrap().key, 0x74);
        assert_eq!(parse("ctrl+Numpad3").unwrap().key, 0x63);
    }

    #[test]
    fn rejects_game_keys_and_junk() {
        for bad in ["KeyL", "shift+KeyL", "ctrl+shift", "ctrl+Nope", "ctrl+KeyA+KeyB", ""] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    /// Uses a combination nothing else binds; the second owner must see a conflict.
    #[test]
    fn conflicts_are_reported() {
        let first = Hotkeys::start(|_| {}).unwrap();
        let second = Hotkeys::start(|_| {}).unwrap();
        let binding = || vec![("live".to_string(), "ctrl+alt+shift+F23".to_string())];
        assert!(first.register(binding()).is_empty());
        assert_eq!(second.register(binding()), ["ctrl+alt+shift+F23"]);
        assert!(first.register(Vec::new()).is_empty());
        assert!(second.register(binding()).is_empty());
    }
}
