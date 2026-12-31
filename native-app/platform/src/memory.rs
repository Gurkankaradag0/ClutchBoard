//! Hands freed memory back to Windows.

use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

/// Compacts the heap and empties the working set; pages come back as they are touched. For when
/// the window goes to the tray, not for while it is on screen.
pub fn give_back() {
    // SAFETY: the process's own heap and handle; `usize::MAX` for both sizes means "trim".
    unsafe {
        HeapCompact(GetProcessHeap(), 0);
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
