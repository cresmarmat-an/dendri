/*!
    Where the mouse is on the whole desktop, read without moving it. Dendri's
    windows use it to let clicks through their empty, see-through parts, which
    they cannot notice from their own pointer events once clicks pass through.
*/

/// The pointer in physical screen pixels, or `None` where the system does not say.
pub fn global_cursor() -> Option<(i32, i32)> {
    imp::global_cursor()
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    pub fn global_cursor() -> Option<(i32, i32)> {
        let mut point = POINT::default();
        // SAFETY: `point` is a valid, writable POINT for the duration of the call.
        unsafe { GetCursorPos(&mut point) }.ok()?;
        Some((point.x, point.y))
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn global_cursor() -> Option<(i32, i32)> {
        None
    }
}
