/*!
    Keeps Axon's own top-level windows out of screenshots and out of the way of
    the agent's clicks.

    On Windows 10 version 2004 (build 19041) and later every window of this process
    gets `WDA_EXCLUDEFROMCAPTURE`, so capture APIs see what is behind it. Earlier
    builds would show a black box instead, so there the windows are hidden for the
    moment of capture. Other systems are not supported yet and report as such.
*/

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use windows::core::BOOL;
    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
        SetWindowDisplayAffinity, ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE,
    };

    /// First build where `WDA_EXCLUDEFROMCAPTURE` exists.
    const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;
    /// Time for the compositor to drop hidden windows before a capture.
    const HIDE_SETTLE: Duration = Duration::from_millis(90);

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

    fn own_windows() -> Vec<HWND> {
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: the callback only touches `windows`, which outlives the call.
        let result = unsafe {
            EnumWindows(
                Some(collect),
                LPARAM(&mut windows as *mut Vec<HWND> as isize),
            )
        };
        if let Err(error) = result {
            tracing::warn!("listing Axon's windows failed: {error}");
        }
        windows
    }

    pub fn exclusion_supported() -> bool {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is sized correctly and lives across the call.
        let status = unsafe { RtlGetVersion(&mut info) };
        status.is_ok()
            && (info.dwMajorVersion > 10
                || (info.dwMajorVersion == 10 && info.dwBuildNumber >= EXCLUDE_FROM_CAPTURE_BUILD))
    }

    pub fn exclude_all() -> usize {
        let mut applied = 0;
        for hwnd in own_windows() {
            // SAFETY: `hwnd` is a live top-level window owned by this process.
            match unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
                Ok(()) => applied += 1,
                Err(error) => tracing::debug!("capture exclusion skipped for a window: {error}"),
            }
        }
        applied
    }

    pub fn window_at(x: i32, y: i32) -> bool {
        own_windows().into_iter().any(|hwnd| {
            // SAFETY: query on a window handle from this process.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return false;
            }
            let mut rect = RECT::default();
            // SAFETY: `rect` is a valid out pointer.
            unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
                && x >= rect.left
                && x < rect.right
                && y >= rect.top
                && y < rect.bottom
        })
    }

    pub struct Hidden(Vec<isize>);

    pub fn hide() -> Hidden {
        let hidden: Vec<isize> = own_windows()
            .into_iter()
            // SAFETY: query on a window handle from this process.
            .filter(|hwnd| unsafe { IsWindowVisible(*hwnd) }.as_bool())
            .map(|hwnd| {
                // SAFETY: hiding a window this process owns; it is shown again on drop.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                hwnd.0 as isize
            })
            .collect();
        if !hidden.is_empty() {
            std::thread::sleep(HIDE_SETTLE);
        }
        Hidden(hidden)
    }

    impl Drop for Hidden {
        fn drop(&mut self) {
            for raw in &self.0 {
                // SAFETY: restoring windows hidden by `hide`; a closed window makes this a no-op.
                let _ =
                    unsafe { ShowWindow(HWND(*raw as *mut core::ffi::c_void), SW_SHOWNOACTIVATE) };
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn exclusion_supported() -> bool {
        false
    }

    pub fn exclude_all() -> usize {
        0
    }

    pub fn window_at(_x: i32, _y: i32) -> bool {
        false
    }

    pub struct Hidden;

    pub fn hide() -> Hidden {
        tracing::warn!("hiding Axon's windows during capture is only implemented on Windows");
        Hidden
    }
}

/// Whether this system can exclude windows from capture without hiding them.
pub fn capture_exclusion_supported() -> bool {
    imp::exclusion_supported()
}

/**
    Marks every current window of this process as excluded from capture and
    returns how many were marked. Call again after opening new windows.
*/
pub fn exclude_own_windows_from_capture() -> usize {
    imp::exclude_all()
}

/// Whether a visible Axon window covers this screen point (physical pixels).
pub fn own_window_at(x: i32, y: i32) -> bool {
    imp::window_at(x, y)
}

/// Hides Axon's visible windows until dropped.
pub struct HiddenOwnWindows {
    _hidden: imp::Hidden,
}

impl HiddenOwnWindows {
    pub fn hide() -> Self {
        Self {
            _hidden: imp::hide(),
        }
    }
}
