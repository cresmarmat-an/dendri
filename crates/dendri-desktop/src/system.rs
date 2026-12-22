/*!
    Quick changes to the computer itself: speaker volume, screen brightness, and
    the window the user is working in. Each is one system call, so Dendri can do
    it at once without a model or a screenshot.

    "The user's window" is the topmost visible window that is not Dendri's own,
    since Dendri's prompt bar usually has the focus when the user asks.
*/

use serde::{Deserialize, Serialize};

/// Most a single "louder" or "brighter" moves the level, in percent.
pub const STEP_PERCENT: u8 = 10;

/// A change to a level from 0 to 100 percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Up,
    Down,
    Set(u8),
}

impl Level {
    /// The new level from `current`, both in percent.
    pub fn apply(self, current: u8) -> u8 {
        match self {
            Self::Up => current.saturating_add(STEP_PERCENT).min(100),
            Self::Down => current.saturating_sub(STEP_PERCENT),
            Self::Set(level) => level.min(100),
        }
    }
}

/// What to do with the user's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowAction {
    Minimize,
    Maximize,
    Restore,
    SnapLeft,
    SnapRight,
}

#[derive(Debug, thiserror::Error)]
pub enum SystemError {
    #[error("{0}")]
    Failed(String),
    #[error("no window of yours is open to change")]
    NoWindow,
    #[error("no open window matches \"{0}\"")]
    NotOpen(String),
    #[error("this screen's brightness can't be changed from Windows, which is usual for a separate monitor")]
    NoBrightness,
    #[error("this works on Windows only so far")]
    Unsupported,
}

/// Changes the speaker volume and returns the new level in percent.
pub fn set_volume(change: Level) -> Result<u8, SystemError> {
    imp::set_volume(change)
}

/// Mutes or unmutes the speakers.
pub fn set_muted(muted: bool) -> Result<(), SystemError> {
    imp::set_muted(muted)
}

/// Changes the built-in screen's brightness and returns the new level in percent.
pub fn set_brightness(change: Level) -> Result<u8, SystemError> {
    imp::set_brightness(change)
}

/** Minimizes, maximizes or restores the user's window, and names it. Snapping
needs a key press as well, so it only brings the window to the front here and
the caller presses Windows+Left or Windows+Right. */
pub fn change_window(action: WindowAction) -> Result<String, SystemError> {
    imp::change_window(action)
}

/** Brings the open window whose program or title best matches `name` to the
front, and names it. */
pub fn switch_to(name: &str) -> Result<String, SystemError> {
    imp::switch_to(name)
}

/** The program and title of the window the user works in: the topmost one
that is not Dendri's own. */
pub fn front_window() -> Option<(String, String)> {
    imp::front_window()
}

/// Programs that keep passwords, which Dendri never looks at or types into.
const PASSWORD_MANAGERS: &[&str] = &[
    "1password",
    "bitwarden",
    "dashlane",
    "enpass",
    "keepass",
    "keepassxc",
    "keeper",
    "lastpass",
    "nordpass",
    "proton pass",
    "protonpass",
    "roboform",
];
/// Words browsers put in the title of a private window.
const PRIVATE_TITLES: &[&str] = &[
    "incognito",
    "inprivate",
    "private browsing",
    "private window",
];

/** Why a window with `program` and `title` is private, in words for the
user, or none when it is not. */
pub fn private_window(program: &str, title: &str) -> Option<&'static str> {
    let program = program.to_lowercase();
    let title = title.to_lowercase();
    if PASSWORD_MANAGERS
        .iter()
        .any(|name| program == *name || program.starts_with(name))
    {
        return Some("a password manager");
    }
    PRIVATE_TITLES
        .iter()
        .any(|word| title.contains(word))
        .then_some("a private browser window")
}

/** How well a window with `program` and `title` matches what the user said:
higher is better, none when it does not match at all. */
pub fn window_match(wanted: &str, program: &str, title: &str) -> Option<u8> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let program = program.to_lowercase();
    let title = title.to_lowercase();
    if program == wanted || program == wanted.replace(' ', "") {
        Some(3)
    } else if title.split(" - ").any(|part| part.trim() == wanted) {
        Some(2)
    } else if program.contains(&wanted) || title.contains(&wanted) {
        Some(1)
    } else {
        None
    }
}

#[cfg(windows)]
mod imp {
    use std::process::{Command, Stdio};

    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, SW_MAXIMIZE, SW_MINIMIZE,
        SW_RESTORE, WS_EX_TOOLWINDOW,
    };

    use super::{window_match, Level, SystemError, WindowAction};
    use crate::reach::imp::program_name;

    /// Longest window title read.
    const TITLE_CAPACITY: usize = 512;
    /** Reads and sets the built-in screen's brightness through WMI. The first
    line prints the level, the second sets it when given one. */
    const BRIGHTNESS_SCRIPT: &str = "$now = (Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction Stop | Select-Object -First 1).CurrentBrightness; if ($args.Count -gt 0) { Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{Timeout = 1; Brightness = [byte]$args[0]} | Out-Null; $args[0] } else { $now }";

    fn failed(error: windows::core::Error) -> SystemError {
        SystemError::Failed(error.message())
    }

    /// Runs `body` with COM set up on this thread, and tears it down after.
    fn with_com<T>(body: impl FnOnce() -> Result<T, SystemError>) -> Result<T, SystemError> {
        // SAFETY: balanced below on the same thread when it succeeded.
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let result = body();
        if initialized {
            // SAFETY: balances the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
        result
    }

    fn speakers() -> Result<IAudioEndpointVolume, SystemError> {
        // SAFETY: COM is initialized by the caller; every call gets valid arguments.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(failed)?;
            let device = devices
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(failed)?;
            device.Activate(CLSCTX_ALL, None).map_err(failed)
        }
    }

    pub fn set_volume(change: Level) -> Result<u8, SystemError> {
        with_com(|| {
            let volume = speakers()?;
            // SAFETY: the endpoint is live; levels are 0.0 to 1.0.
            unsafe {
                let now = volume.GetMasterVolumeLevelScalar().map_err(failed)?;
                let current = (now * 100.0).round().clamp(0.0, 100.0) as u8;
                let wanted = change.apply(current);
                volume
                    .SetMasterVolumeLevelScalar(f32::from(wanted) / 100.0, std::ptr::null())
                    .map_err(failed)?;
                // Turning the volume up means the user wants to hear it.
                if wanted > 0 {
                    volume.SetMute(false, std::ptr::null()).map_err(failed)?;
                }
                Ok(wanted)
            }
        })
    }

    pub fn set_muted(muted: bool) -> Result<(), SystemError> {
        with_com(|| {
            let volume = speakers()?;
            // SAFETY: the endpoint is live.
            unsafe { volume.SetMute(muted, std::ptr::null()) }.map_err(failed)
        })
    }

    pub fn set_brightness(change: Level) -> Result<u8, SystemError> {
        let current = brightness(None)?;
        let wanted = change.apply(current);
        brightness(Some(wanted))
    }

    /// Reads the brightness, or sets it to `level`, through PowerShell.
    fn brightness(level: Option<u8>) -> Result<u8, SystemError> {
        use std::os::windows::process::CommandExt as _;
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
            .arg(BRIGHTNESS_SCRIPT)
            .args(level.map(|level| level.to_string()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // CREATE_NO_WINDOW: no console flashes up over the user's apps.
            .creation_flags(0x0800_0000);
        let output = command
            .output()
            .map_err(|error| SystemError::Failed(error.to_string()))?;
        let text = String::from_utf8_lossy(&output.stdout);
        text.trim()
            .lines()
            .last()
            .and_then(|line| line.trim().parse::<u8>().ok())
            .filter(|_| output.status.success())
            .ok_or(SystemError::NoBrightness)
    }

    /// One top-level window the user could mean.
    struct Candidate {
        hwnd: HWND,
        program: String,
        title: String,
    }

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut Vec<Candidate>` passed by `candidates`, alive for the whole enumeration.
        let found = unsafe { &mut *(lparam.0 as *mut Vec<Candidate>) };
        if let Some(candidate) = candidate(hwnd) {
            found.push(candidate);
        }
        BOOL(1)
    }

    /// The window if it is one the user works in: visible, titled, not a tool window and not Dendri's.
    fn candidate(hwnd: HWND) -> Option<Candidate> {
        // SAFETY: plain queries on a handle EnumWindows gave.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return None;
            }
            let extended = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if extended & WS_EX_TOOLWINDOW.0 != 0 {
                return None;
            }
            let mut process = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == GetCurrentProcessId() {
                return None;
            }
        }
        let mut buffer = [0u16; TITLE_CAPACITY];
        // SAFETY: `buffer` is a valid out buffer whose length the slice passes.
        let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
        let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
        let title = String::from_utf16_lossy(&buffer[..length]);
        if title.trim().is_empty() {
            return None;
        }
        Some(Candidate {
            hwnd,
            program: program_name(hwnd).unwrap_or_default(),
            title,
        })
    }

    /// The user's windows, topmost first.
    fn candidates() -> Vec<Candidate> {
        let mut found: Vec<Candidate> = Vec::new();
        // SAFETY: the callback only touches `found`, which outlives the call.
        let listed = unsafe { EnumWindows(Some(collect), LPARAM(&mut found as *mut _ as isize)) };
        if let Err(error) = listed {
            tracing::warn!(%error, "could not list the open windows");
        }
        found
    }

    fn name_of(candidate: &Candidate) -> String {
        if candidate.program.is_empty() {
            candidate.title.clone()
        } else {
            candidate.program.clone()
        }
    }

    /** Brings `hwnd` to the front. Windows lets only the app in front do that,
    so a tap of Alt first tells it the user is acting. */
    fn bring_forward(hwnd: HWND) {
        // SAFETY: plain input and window calls with a live handle.
        unsafe {
            keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn change_window(action: WindowAction) -> Result<String, SystemError> {
        let window = candidates()
            .into_iter()
            // SAFETY: plain query on a live handle.
            .find(|candidate| {
                !unsafe { IsIconic(candidate.hwnd) }.as_bool() || action == WindowAction::Restore
            })
            .ok_or(SystemError::NoWindow)?;
        let show = match action {
            WindowAction::Minimize => Some(SW_MINIMIZE),
            WindowAction::Maximize => Some(SW_MAXIMIZE),
            WindowAction::Restore => Some(SW_RESTORE),
            WindowAction::SnapLeft | WindowAction::SnapRight => None,
        };
        match show {
            // SAFETY: plain window call with a live handle.
            Some(show) => {
                let _ = unsafe { ShowWindow(window.hwnd, show) };
            }
            None => bring_forward(window.hwnd),
        }
        Ok(name_of(&window))
    }

    pub fn front_window() -> Option<(String, String)> {
        candidates()
            .into_iter()
            .next()
            .map(|window| (window.program, window.title))
    }

    pub fn switch_to(name: &str) -> Result<String, SystemError> {
        let found = candidates()
            .into_iter()
            .filter_map(|candidate| {
                window_match(name, &candidate.program, &candidate.title)
                    .map(|score| (score, candidate))
            })
            // Topmost first, so among equal matches the most recent wins.
            .fold(
                None::<(u8, Candidate)>,
                |best, (score, candidate)| match best {
                    Some((top, _)) if top >= score => best,
                    _ => Some((score, candidate)),
                },
            )
            .map(|(_, candidate)| candidate)
            .ok_or_else(|| SystemError::NotOpen(name.to_owned()))?;
        bring_forward(found.hwnd);
        Ok(name_of(&found))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Level, SystemError, WindowAction};

    pub fn set_volume(_change: Level) -> Result<u8, SystemError> {
        Err(SystemError::Unsupported)
    }

    pub fn set_muted(_muted: bool) -> Result<(), SystemError> {
        Err(SystemError::Unsupported)
    }

    pub fn set_brightness(_change: Level) -> Result<u8, SystemError> {
        Err(SystemError::Unsupported)
    }

    pub fn change_window(_action: WindowAction) -> Result<String, SystemError> {
        Err(SystemError::Unsupported)
    }

    pub fn switch_to(_name: &str) -> Result<String, SystemError> {
        Err(SystemError::Unsupported)
    }

    pub fn front_window() -> Option<(String, String)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_move_by_a_step_and_stay_in_range() {
        assert_eq!(Level::Up.apply(45), 55);
        assert_eq!(Level::Up.apply(95), 100);
        assert_eq!(Level::Down.apply(5), 0);
        assert_eq!(Level::Set(140).apply(20), 100);
        assert_eq!(Level::Set(30).apply(80), 30);
    }

    #[test]
    fn password_managers_and_private_windows_are_told_apart() {
        assert_eq!(
            private_window("1Password", "1Password"),
            Some("a password manager")
        );
        assert_eq!(
            private_window("KeePassXC", "Passwords.kdbx"),
            Some("a password manager")
        );
        assert_eq!(
            private_window("chrome", "New Tab - Google Chrome (Incognito)"),
            Some("a private browser window")
        );
        assert_eq!(
            private_window("msedge", "New tab - [InPrivate] - Microsoft Edge"),
            Some("a private browser window")
        );
        assert_eq!(
            private_window("firefox", "Mozilla Firefox Private Browsing"),
            Some("a private browser window")
        );
        assert_eq!(private_window("chrome", "Inbox - Google Chrome"), None);
        assert_eq!(
            private_window("notepad", "keeper notes.txt - Notepad"),
            None
        );
    }

    #[test]
    fn windows_match_by_program_then_title() {
        assert_eq!(
            window_match("chrome", "chrome", "Inbox - Google Chrome"),
            Some(3)
        );
        assert_eq!(
            window_match("Google Chrome", "chrome", "Inbox - Google Chrome"),
            Some(2)
        );
        assert_eq!(
            window_match("inbox", "chrome", "Inbox - Google Chrome"),
            Some(2)
        );
        assert_eq!(
            window_match("google", "chrome", "Inbox - Google Chrome"),
            Some(1)
        );
        assert_eq!(
            window_match("vs code", "Code", "main.rs - Visual Studio Code"),
            None
        );
        assert_eq!(window_match("  ", "chrome", "Chrome"), None);
        assert_eq!(window_match("file explorer", "fileexplorer", ""), Some(3));
    }
}
