/*!
    What this system is and how its user reads the time.
*/

/// The system's name for a report, such as "Windows 11 (build 26100)".
pub fn name() -> String {
    imp::name()
}

/// Whether the user's system shows 15:00 rather than 3:00 PM.
pub fn uses_24_hours() -> bool {
    imp::uses_24_hours()
}

#[cfg(windows)]
mod imp {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};

    use crate::registry::{read, Hive};

    const VERSION_KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    /// The first build called Windows 11, whose registry still says Windows 10.
    const FIRST_WINDOWS_11: u32 = 22_000;
    /// Room for one digit and the NUL after it.
    const ANSWER: usize = 4;

    pub fn name() -> String {
        let build = read(Hive::Machine, VERSION_KEY, "CurrentBuildNumber").unwrap_or_default();
        let major = match build.parse::<u32>() {
            Ok(number) if number >= FIRST_WINDOWS_11 => "Windows 11",
            Ok(_) => "Windows 10",
            Err(_) => return "Windows".to_owned(),
        };
        format!("{major} (build {build})")
    }

    pub fn uses_24_hours() -> bool {
        let mut answer = [0_u16; ANSWER];
        // No name means the user's own region settings.
        let users_own = PCWSTR::null();
        // SAFETY: a null name is allowed, and the buffer's length goes with it.
        let length = unsafe { GetLocaleInfoEx(users_own, LOCALE_ITIME, Some(&mut answer)) };
        length > 0 && answer[0] == u16::from(b'1')
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn name() -> String {
        std::env::consts::OS.to_owned()
    }

    pub fn uses_24_hours() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_system_has_a_name() {
        let name = super::name();
        assert!(!name.trim().is_empty());
        if cfg!(windows) {
            assert!(name.contains("build"), "{name}");
        }
    }
}
