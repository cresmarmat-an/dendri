/*!
    Starting Dendri when the user signs in to Windows. The zip build adds itself
    to the user's own Run list in the registry, the same place Windows' Startup
    apps page reads, so the user can also turn it off there. The Microsoft Store
    build runs in a package, whose registry writes Windows keeps to the package,
    so there the choice is not offered.
*/

/// The name Dendri's entry has in the Run list.
const ENTRY: &str = "Dendri";

/// Whether this copy of Dendri can start itself at sign-in.
pub fn available() -> bool {
    imp::available()
}

/// Whether Dendri starts when the user signs in.
pub fn enabled() -> bool {
    imp::enabled(ENTRY)
}

/// Starts this copy of Dendri at sign-in, or stops doing so.
pub fn set_enabled(on: bool) -> Result<(), String> {
    if !available() {
        return Err("This copy of Dendri cannot start itself when you sign in.".into());
    }
    if on {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        // Quoted, so a folder with spaces in its name still runs the right program.
        imp::add(ENTRY, &format!("\"{}\"", program.display()))
    } else {
        imp::remove(ENTRY)
    }
}

#[cfg(windows)]
mod imp {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, WIN32_ERROR,
    };
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    };

    /// The user's own list of programs Windows starts at sign-in.
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    pub fn available() -> bool {
        let mut length = 0_u32;
        // SAFETY: asks only for the length; no buffer is passed, so nothing is written but `length`.
        let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
        // A packaged app is told its name needs a bigger buffer; any other answer means no package.
        result != ERROR_INSUFFICIENT_BUFFER
    }

    pub fn enabled(entry: &str) -> bool {
        let key = wide(RUN_KEY);
        let name = wide(entry);
        let mut size = 0_u32;
        // SAFETY: both strings are NUL-terminated and outlive the call; only the size is read.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut size),
            )
        };
        result == ERROR_SUCCESS
    }

    pub fn add(entry: &str, command: &str) -> Result<(), String> {
        let key = open_run_key()?;
        let name = wide(entry);
        let data: Vec<u8> = wide(command)
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        // SAFETY: `key` is open for writing, `name` is NUL-terminated, `data` is a NUL-terminated UTF-16 string.
        let result =
            unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) };
        checked(result, "add Dendri to the programs that start at sign-in")
    }

    pub fn remove(entry: &str) -> Result<(), String> {
        let key = open_run_key()?;
        let name = wide(entry);
        // SAFETY: `key` is open for writing and `name` is NUL-terminated.
        let result = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        checked(
            result,
            "remove Dendri from the programs that start at sign-in",
        )
    }

    /// An open registry key, closed when dropped.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the key was opened by RegCreateKeyExW and is closed only here.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn open_run_key() -> Result<Key, String> {
        let path = wide(RUN_KEY);
        let mut key = HKEY::default();
        // SAFETY: `path` is NUL-terminated and outlives the call; `key` receives the handle.
        let result = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                PWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        };
        checked(result, "open the programs that start at sign-in")?;
        Ok(Key(key))
    }

    fn checked(result: WIN32_ERROR, doing: &str) -> Result<(), String> {
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "Could not {doing}: {}",
                windows::core::Error::from(result.to_hresult()).message()
            ))
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(not(windows))]
mod imp {
    /// Starting at sign-in is a Windows feature for now.
    pub fn available() -> bool {
        false
    }

    pub fn enabled(_entry: &str) -> bool {
        false
    }

    pub fn add(_entry: &str, _command: &str) -> Result<(), String> {
        Err("Starting at sign-in works on Windows only.".into())
    }

    pub fn remove(_entry: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::imp;

    /// Adds and removes a test entry, leaving Dendri's own entry alone.
    #[test]
    fn an_entry_can_be_added_and_removed() {
        if !imp::available() {
            return;
        }
        let entry = "DendriStartupTest";
        imp::add(entry, "\"C:\\Dendri Test\\dendri.exe\"").expect("the entry is added");
        assert!(imp::enabled(entry));
        imp::remove(entry).expect("the entry is removed");
        assert!(!imp::enabled(entry));
        imp::remove(entry).expect("removing it twice is fine");
    }
}
