/*!
    Keeps one Dendri running per user session. Two copies would put two docks on
    the same spot, fight over the same shortcuts and overwrite each other's tool
    bridge file, so a second launch hands over to the first and quits.
*/

/// Whether this process is the only Dendri, or another one was already running.
pub enum Instance {
    /// This is the only copy. Keep the guard alive for as long as the app runs.
    First(Guard),
    /// Another copy is running and has been brought forward.
    AlreadyRunning,
}

#[cfg(windows)]
mod imp {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_SHOWNOACTIVATE,
    };

    use super::Instance;

    /// Holds the named mutex that marks this copy as the running one.
    pub struct Guard(HANDLE);

    impl Drop for Guard {
        fn drop(&mut self) {
            if self.0.is_invalid() {
                return;
            }
            // SAFETY: the handle came from CreateMutexW and is closed only here.
            if let Err(error) = unsafe { CloseHandle(self.0) } {
                tracing::warn!("could not release the single-instance lock: {error}");
            }
        }
    }

    pub fn claim(lock_name: &str, window_title: &str) -> Instance {
        let name = wide(lock_name);
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let created = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
        let handle = match created {
            Ok(handle) => handle,
            Err(error) => {
                /* Without the lock Dendri cannot tell whether another copy runs, so it
                starts anyway rather than refusing to open at all. */
                tracing::warn!("could not create the single-instance lock: {error}");
                return Instance::First(Guard(HANDLE::default()));
            }
        };
        // SAFETY: reads the error code CreateMutexW just set on this thread.
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let guard = Guard(handle);
        if !already {
            return Instance::First(guard);
        }
        drop(guard);
        bring_forward(window_title);
        Instance::AlreadyRunning
    }

    fn bring_forward(window_title: &str) {
        let title = wide(window_title);
        // SAFETY: `title` is a NUL-terminated UTF-16 string that outlives the call.
        let Ok(hwnd) = (unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }) else {
            tracing::info!("another Dendri is starting up; leaving it to finish");
            return;
        };
        // SAFETY: `hwnd` was just found; both calls only change its z-order and focus.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Instance;

    /// Other systems get no lock yet; every launch runs.
    pub struct Guard;

    pub fn claim(_lock_name: &str, _window_title: &str) -> Instance {
        Instance::First(Guard)
    }
}

pub use imp::Guard;

/**
    Claims the lock named `lock_name` for this user session. When another copy
    already holds it, its window titled `window_title` is brought forward and
    `AlreadyRunning` is returned, so the caller should exit.
*/
pub fn claim_single_instance(lock_name: &str, window_title: &str) -> Instance {
    imp::claim(lock_name, window_title)
}
