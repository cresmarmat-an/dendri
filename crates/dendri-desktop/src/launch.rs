//! Opens links, system settings pages and console programs for the user.

use std::path::Path;

use crate::DesktopError;

/** Starts `program` in a console window of its own, for steps the user does
themselves, such as signing in to a CLI. Dendri does not read or type into it. */
pub fn console(program: &Path, args: &[String]) -> Result<(), DesktopError> {
    imp::console(program, args)
}

/// Opens `target`, such as `https://...` or `ms-settings:privacy-speech`.
pub fn open(target: &str) -> Result<(), DesktopError> {
    if target.trim().is_empty() {
        return Err(DesktopError::Launch("nothing to open".into()));
    }
    imp::open(target)
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::Path;

    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::DesktopError;

    /// ShellExecute returns a value above this on success.
    const SHELL_OK_ABOVE: isize = 32;
    /// Gives the program a console window of its own instead of none.
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

    pub fn console(program: &Path, args: &[String]) -> Result<(), DesktopError> {
        std::process::Command::new(program)
            .args(args)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|error| {
                DesktopError::Launch(format!("could not start {}: {error}", program.display()))
            })
    }

    pub fn open(target: &str) -> Result<(), DesktopError> {
        let target = HSTRING::from(target);
        // SAFETY: every string outlives the call and no window handle is passed.
        let result = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
        if result.0 as isize > SHELL_OK_ABOVE {
            Ok(())
        } else {
            Err(DesktopError::Launch(format!(
                "Windows could not open {target} (code {})",
                result.0 as isize
            )))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use crate::DesktopError;

    /// There is no one terminal to open here, so the user gets the command to run.
    pub fn console(program: &Path, args: &[String]) -> Result<(), DesktopError> {
        let command = std::iter::once(program.display().to_string())
            .chain(args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ");
        Err(DesktopError::Launch(format!(
            "open a terminal and run {command}"
        )))
    }

    /// The program that opens links on this system.
    const OPENER: &str = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    pub fn open(target: &str) -> Result<(), DesktopError> {
        std::process::Command::new(OPENER)
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|error| DesktopError::Launch(format!("{OPENER} {target}: {error}")))
    }
}
