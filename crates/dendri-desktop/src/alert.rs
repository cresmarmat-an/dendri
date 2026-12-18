/*!
    A plain system message box for the moments Dendri has no window of its own to
    speak through, such as a failed start or a crash. Release builds have no
    console, so without this a failure would look like nothing happened.
*/

#[cfg(windows)]
mod imp {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    };

    pub fn show_error(title: &str, text: &str) {
        let (title, text) = (HSTRING::from(title), HSTRING::from(text));
        // SAFETY: both strings outlive the call, and no owner window is passed.
        unsafe {
            MessageBoxW(
                None,
                &text,
                &title,
                MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn show_error(title: &str, text: &str) {
        eprintln!("{title}: {text}");
    }
}

/// Shows `text` in a modal error box titled `title`, and returns once the user closes it.
pub fn show_error(title: &str, text: &str) {
    imp::show_error(title, text);
}
