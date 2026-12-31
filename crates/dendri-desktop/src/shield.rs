/*!
    Keeps Dendri's own top-level windows out of screenshots and out of the way of
    the agent's clicks.

    On Windows 10 version 2004 (build 19041) and later every window of this process
    gets `WDA_EXCLUDEFROMCAPTURE`, so capture APIs see what is behind it. Earlier
    builds would show a black box instead, so there the windows are hidden for the
    moment of capture. Other systems are not supported yet and report as such.
*/

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether Dendri's windows appear in screenshots, the user's own and the agent's.
static SHOWN_IN_CAPTURES: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use windows::Wdk::System::SystemServices::RtlGetVersion;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SetWindowDisplayAffinity, ShowWindow,
        WindowFromPoint, GWL_EXSTYLE, SW_HIDE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
        WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };

    use crate::own::{own_windows, window_text, Applied};

    /// Windows already excluded; setting it again on every pass made them redraw.
    static EXCLUDED: Applied = Applied::new();

    /// First build where `WDA_EXCLUDEFROMCAPTURE` exists.
    const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;
    /// Time for the compositor to drop hidden windows before a capture.
    const HIDE_SETTLE: Duration = Duration::from_millis(90);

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
        if super::SHOWN_IN_CAPTURES.load(Ordering::SeqCst) {
            return 0;
        }
        let mut applied = 0;
        for hwnd in EXCLUDED.pending(own_windows()) {
            // SAFETY: `hwnd` is a live top-level window owned by this process.
            match unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
                Ok(()) => {
                    applied += 1;
                    EXCLUDED.mark(hwnd);
                }
                Err(error) => tracing::debug!("capture exclusion skipped for a window: {error}"),
            }
        }
        applied
    }

    /// Lets every Dendri window be captured again; later windows are simply never excluded.
    pub fn include_all() {
        EXCLUDED.forget_all();
        for hwnd in own_windows() {
            // SAFETY: `hwnd` is a live top-level window owned by this process.
            if let Err(error) = unsafe { SetWindowDisplayAffinity(hwnd, WDA_NONE) } {
                tracing::debug!("could not let a window be captured: {error}");
            }
        }
    }

    pub fn window_at(x: i32, y: i32) -> bool {
        own_windows().into_iter().any(|hwnd| {
            // SAFETY: query on a window handle from this process.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return false;
            }
            /* The pointer layer never catches a click, so it never stands in the way.
            The prompt bar only lets clicks through while the pointer is off its
            controls, so it still counts. */
            let layer = WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
            // SAFETY: reading the style of a window this process owns.
            let extended = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
            if extended & layer == layer {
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

    pub fn clicked_title(x: i32, y: i32) -> Option<String> {
        // SAFETY: plain hit test; clicks pass through the same windows as this does.
        let hit = unsafe { WindowFromPoint(POINT { x, y }) };
        own_windows()
            .contains(&hit)
            .then(|| String::from_utf16_lossy(&window_text(hit)))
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

    pub fn include_all() {}

    pub fn window_at(_x: i32, _y: i32) -> bool {
        false
    }

    pub fn clicked_title(_x: i32, _y: i32) -> Option<String> {
        None
    }

    pub struct Hidden;

    pub fn hide() -> Hidden {
        tracing::warn!("hiding Dendri's windows during capture is only implemented on Windows");
        Hidden
    }
}

/** Chooses whether Dendri's windows appear in screenshots, the user's own and
the ones Dendri takes. Off by default, so the model sees what is behind them. */
pub fn show_own_windows_in_captures(shown: bool) {
    if SHOWN_IN_CAPTURES.swap(shown, Ordering::SeqCst) == shown {
        return;
    }
    if shown {
        imp::include_all();
    } else {
        imp::exclude_all();
    }
}

/// Whether Dendri's windows currently appear in screenshots.
pub fn own_windows_shown_in_captures() -> bool {
    SHOWN_IN_CAPTURES.load(Ordering::SeqCst)
}

/// Whether this system can exclude windows from capture without hiding them.
pub fn capture_exclusion_supported() -> bool {
    imp::exclusion_supported()
}

/**
    Marks every window of this process as excluded from capture and returns how
    many were newly marked. Each window is marked once; call again after opening
    new windows.
*/
pub fn exclude_own_windows_from_capture() -> usize {
    imp::exclude_all()
}

/// Whether a visible Dendri window covers this screen point (physical pixels).
pub fn own_window_at(x: i32, y: i32) -> bool {
    imp::window_at(x, y)
}

/// The title of the Dendri window a click at this screen point (physical pixels) would reach.
pub fn own_window_clicked_at(x: i32, y: i32) -> Option<String> {
    imp::clicked_title(x, y)
}

/// Hides Dendri's visible windows until dropped.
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
