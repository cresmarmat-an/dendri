//! Lists the top-level windows that belong to this process.

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
};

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

/**
    Windows a one-time change was already applied to, so it is applied once per
    window instead of again on every pass. Calling the system again on a window
    that already has the change can make it redraw, which shows as a flicker.
*/
pub struct Applied(std::sync::Mutex<Vec<isize>>);

impl Applied {
    pub const fn new() -> Self {
        Self(std::sync::Mutex::new(Vec::new()))
    }

    /// The windows of `candidates` this change has not reached yet.
    pub fn pending(&self, candidates: Vec<HWND>) -> Vec<HWND> {
        let mut done = self.lock();
        /* A closed window's handle can be reused later, so forget closed ones.
        SAFETY: plain query; a stale handle only returns false. */
        done.retain(|raw| unsafe { IsWindow(Some(as_hwnd(*raw))) }.as_bool());
        candidates
            .into_iter()
            .filter(|hwnd| !done.contains(&(hwnd.0 as isize)))
            .collect()
    }

    pub fn mark(&self, hwnd: HWND) {
        self.lock().push(hwnd.0 as isize);
    }

    /// Forgets every window, after the change was undone on all of them.
    pub fn forget_all(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<isize>> {
        // The list holds plain numbers, so a panic elsewhere cannot leave it broken.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn as_hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

/// This process's top-level window with exactly this title, if it has one.
pub fn own_window_titled(title: &str) -> Option<HWND> {
    let wanted: Vec<u16> = title.encode_utf16().collect();
    own_windows()
        .into_iter()
        .find(|hwnd| window_text(*hwnd) == wanted)
}

/// A window's title in UTF-16, up to 256 units.
pub fn window_text(hwnd: HWND) -> Vec<u16> {
    let mut buffer = [0u16; 256];
    // SAFETY: `buffer` is a valid out buffer whose length is passed by the slice.
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    let length = usize::try_from(length).unwrap_or_default();
    buffer[..length.min(buffer.len())].to_vec()
}
