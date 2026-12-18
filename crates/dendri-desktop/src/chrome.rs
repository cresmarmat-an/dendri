/*!
    Strips the system frame from Dendri's frameless windows.

    winit gives undecorated windows a hidden caption so Windows can draw a drop
    shadow around them. On Windows 11 that also brings rounded corners, a one
    pixel border and the compositor's transition animations. Around a window whose
    pixels are mostly transparent, such as Dendri's dock or the prompt bar, those show
    up as a pale glass box. This turns all of that off, so only what Dendri paints is
    visible. Windows with a real title bar, such as Settings, are left alone.
*/

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMSBT_NONE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_NCRENDERING_POLICY, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TRANSITIONS_FORCEDISABLED,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, IsWindowVisible};

    use crate::own::{own_windows, Applied};

    /// Windows already flattened; each is changed once, since changing it again redraws it.
    static FLATTENED: Applied = Applied::new();

    /// Pixels a frameless window's client area may differ from its outer size.
    const FRAMELESS_SLACK: i32 = 2;

    fn size(rect: &RECT) -> (i32, i32) {
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// A window counts as frameless when its client area fills its outer rectangle.
    fn is_frameless(hwnd: HWND) -> bool {
        let mut outer = RECT::default();
        let mut client = RECT::default();
        // SAFETY: both rects are valid out pointers and `hwnd` belongs to this process.
        let measured = unsafe { GetWindowRect(hwnd, &mut outer).is_ok() }
            && unsafe { GetClientRect(hwnd, &mut client).is_ok() };
        if !measured {
            return false;
        }
        let ((outer_w, outer_h), (client_w, client_h)) = (size(&outer), size(&client));
        (outer_w - client_w).abs() <= FRAMELESS_SLACK
            && (outer_h - client_h).abs() <= FRAMELESS_SLACK
    }

    fn set<T>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) -> bool {
        // SAFETY: `value` lives across the call and its size is passed alongside it.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const T as *const c_void,
                std::mem::size_of::<T>() as u32,
            )
        };
        /* Windows 10 lacks the corner, border and backdrop attributes; failing those
        is expected there and the shadow attribute alone still removes the box. */
        if let Err(error) = &result {
            tracing::debug!("window attribute {} not applied: {error}", attribute.0);
        }
        result.is_ok()
    }

    pub fn flatten_frameless() -> usize {
        let mut flattened = 0;
        for hwnd in FLATTENED.pending(own_windows()) {
            // SAFETY: query on a window handle from this process.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() || !is_frameless(hwnd) {
                continue;
            }
            let shadow_off = set(hwnd, DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED);
            set(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                windows::core::BOOL(1),
            );
            set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
            set(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
            set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
            if shadow_off {
                flattened += 1;
            }
            FLATTENED.mark(hwnd);
        }
        flattened
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn flatten_frameless() -> usize {
        0
    }
}

/**
    Removes the system shadow, border, rounded corners and transitions from every
    visible frameless Dendri window and returns how many were changed. Each window
    is changed once; calling again only reaches windows opened since.
*/
pub fn flatten_frameless_windows() -> usize {
    imp::flatten_frameless()
}
