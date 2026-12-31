//! Win32 helpers for the app's own windows: lookup, exe-resource icons, manual move / resize.

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetCursorPos, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON,
    SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos, SystemParametersInfoW, WM_GETICON, WM_SETICON,
};

/// Resource id `winresource` gives the exe icon.
pub const ICON_RESOURCE: u16 = 1;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Search {
    title: Vec<u16>,
    found: isize,
}

unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> i32 {
    // SAFETY: `data` is the `Search` on the caller's stack for the whole enumeration.
    unsafe {
        let search = &mut *(data as *mut Search);
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid != GetCurrentProcessId() {
            return 1;
        }
        let mut text = [0u16; 256];
        let len = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        if text[..len] == search.title[..] {
            search.found = window as isize;
            return 0;
        }
        1
    }
}

/// The top level window of this process with exactly this title.
pub fn find_own(title: &str) -> Option<isize> {
    let mut search = Search { title: title.encode_utf16().collect(), found: 0 };
    // SAFETY: the callback only uses `search`, which outlives the call.
    unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut search) as LPARAM) };
    (search.found != 0).then_some(search.found)
}

/// Outer rectangle in physical pixels: `(x, y, width, height)`.
pub fn rect(window: isize) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: valid out pointer; a stale handle only fails.
    (unsafe { GetWindowRect(window as HWND, &mut r) } != 0).then(|| (r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// Moves and resizes without activating.
pub fn set_rect(window: isize, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: as above.
    unsafe { SetWindowPos(window as HWND, std::ptr::null_mut(), x, y, width, height, SWP_NOACTIVATE | SWP_NOZORDER) };
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: valid out pointer.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Pixels per logical pixel where the window is.
pub fn scale(window: isize) -> f64 {
    // SAFETY: a stale handle gives 0.
    let dpi = unsafe { GetDpiForWindow(window as HWND) };
    if dpi == 0 { system_scale() } else { f64::from(dpi) / 96.0 }
}

pub fn system_scale() -> f64 {
    // SAFETY: no preconditions.
    f64::from(unsafe { GetDpiForSystem() }) / 96.0
}

/// Side of a notification area icon on the taskbar's monitor.
pub fn tray_icon_size() -> u32 {
    // SAFETY: constant class name; a missing taskbar only gives a null handle.
    unsafe {
        let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null());
        let mut dpi = if taskbar.is_null() { 0 } else { GetDpiForWindow(taskbar) };
        if dpi == 0 {
            dpi = GetDpiForSystem();
        }
        GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as u32
    }
}

/// Gives the window the exe's own icon at the exact sizes of its monitor (title bar, Alt+Tab,
/// taskbar). Cheap when already set, so it can run every frame.
pub fn apply_icons(window: isize) {
    let w = window as HWND;
    // SAFETY: plain calls on a window handle; LR_SHARED icons are owned by the system.
    unsafe {
        let dpi = GetDpiForWindow(w);
        if dpi == 0 {
            return;
        }
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let side = GetSystemMetricsForDpi(metric, dpi);
            let icon = LoadImageW(GetModuleHandleW(std::ptr::null()), ICON_RESOURCE as usize as *const u16, IMAGE_ICON, side, side, LR_SHARED);
            if !icon.is_null() && SendMessageW(w, WM_GETICON, kind as usize, 0) != icon as isize {
                SendMessageW(w, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

/// The "scroll one page at a time" wheel setting.
pub const WHEEL_PAGE: u32 = u32::MAX;

/// (lines, characters) one wheel notch scrolls, as set in Windows. 3 each by default.
pub fn wheel_scroll_amounts() -> (u32, u32) {
    let get = |action| {
        let mut value: u32 = 3;
        // SAFETY: both actions write one u32.
        unsafe { SystemParametersInfoW(action, 0, std::ptr::from_mut(&mut value).cast(), 0) };
        value
    };
    (get(SPI_GETWHEELSCROLLLINES), get(SPI_GETWHEELSCROLLCHARS))
}

#[cfg(test)]
mod tests {
    #[test]
    fn unknown_title_and_sizes() {
        assert_eq!(super::find_own("no such window 7f3a"), None);
        assert!(super::tray_icon_size() >= 16);
    }
}
