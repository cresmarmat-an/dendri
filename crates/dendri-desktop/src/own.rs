//! Lists the top-level windows that belong to this process.

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId};

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `&mut Vec<HWND>` passed by `own_windows`, alive for the whole enumeration.
    let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    let mut process = 0u32;
    // SAFETY: `hwnd` comes from EnumWindows and `process` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    // SAFETY: plain query with no pointers.
    if process == unsafe { GetCurrentProcessId() } {
        windows.push(hwnd);
    }
    BOOL(1)
}

/// Every top-level window this process owns, visible or not.
pub fn own_windows() -> Vec<HWND> {
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: the callback only touches `windows`, which outlives the call.
    let result = unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(&mut windows as *mut Vec<HWND> as isize),
        )
    };
    if let Err(error) = result {
        tracing::warn!("listing Dendri's windows failed: {error}");
    }
    windows
}
