/*!
    Lets clicks fall through the clear parts of a Dendri window to whatever is
    underneath.

    winit does this by adding and removing the layered style each time, and a
    window that becomes layered is not drawn again until its layered attributes
    are set, which winit never does. The window blinks out on every switch. Here
    the window becomes layered once, with its attributes set at the same moment,
    and after that only the click-through bit changes.
*/

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, GWL_EXSTYLE,
        LWA_COLORKEY, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    /// Magenta as COLORREF (0x00BBGGRR): a color Dendri never paints.
    const UNUSED_KEY: u32 = 0x00FF_00FF;
    const OPAQUE: u8 = 255;

    use crate::own::own_window_titled;

    pub fn set(title: &str, through: bool) -> bool {
        let Some(hwnd) = own_window_titled(title) else {
            return false;
        };
        apply(hwnd, through);
        true
    }

    fn apply(hwnd: HWND, through: bool) {
        // SAFETY: reading the style of a window this process owns.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let mut wanted = style | WS_EX_LAYERED.0;
        if through {
            wanted |= WS_EX_TRANSPARENT.0;
        } else {
            wanted &= !WS_EX_TRANSPARENT.0;
        }
        if wanted == style {
            return;
        }
        // SAFETY: changing only the extended style bits of a window this process owns.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize) };
        if style & WS_EX_LAYERED.0 == 0 {
            /* A color key that nothing draws keeps the per-pixel transparency the
            window already has; GLFW does the same. Black is avoided because a
            black key keeps old hit areas after the window changes size. */
            // SAFETY: `hwnd` is a live window of this process that is now layered.
            let result = unsafe {
                SetLayeredWindowAttributes(hwnd, COLORREF(UNUSED_KEY), OPAQUE, LWA_COLORKEY)
            };
            if let Err(error) = result {
                tracing::warn!("could not keep a click-through window visible: {error}");
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set(_title: &str, _through: bool) -> bool {
        false
    }
}

/**
    Makes the Dendri window with this title let clicks through, or catch them
    again. Returns false when there is no such window or this system needs the
    windowing library's own switch instead.
*/
pub fn set_click_through(title: &str, through: bool) -> bool {
    imp::set(title, through)
}
