/*!
    Whether the user is at the computer, so a scheduled task does not start
    under their hands or behind a locked screen.
*/

use std::time::Duration;

/// How long since the user last touched the mouse or keyboard; nothing when the system does not say.
pub fn idle() -> Option<Duration> {
    imp::idle()
}

/// Whether the screen is locked, where nothing can be clicked or seen.
pub fn locked() -> bool {
    imp::locked()
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    pub fn idle() -> Option<Duration> {
        let mut last = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `last` is a valid out pointer whose size is set.
        if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
            return None;
        }
        // SAFETY: plain query. Both counts wrap after 49 days, and so does the difference.
        let now = unsafe { GetTickCount() };
        Some(Duration::from_millis(u64::from(
            now.wrapping_sub(last.dwTime),
        )))
    }

    pub fn locked() -> bool {
        // SAFETY: asks only to read; the lock screen's desktop refuses that.
        match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
            Ok(desktop) => {
                // SAFETY: the handle was opened just above and is closed only here.
                if let Err(error) = unsafe { CloseDesktop(desktop) } {
                    tracing::debug!(%error, "could not close the desktop handle");
                }
                false
            }
            Err(_) => true,
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::time::Duration;

    pub fn idle() -> Option<Duration> {
        None
    }

    pub fn locked() -> bool {
        false
    }
}
