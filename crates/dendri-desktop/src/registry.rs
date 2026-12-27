/*!
    Short texts in the Windows registry, in the user's own hive and the
    machine's. Everything here is Windows only.
*/

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_SZ,
};

/// Where a key lives.
#[derive(Debug, Clone, Copy)]
pub enum Hive {
    User,
    Machine,
}

impl Hive {
    fn root(self) -> HKEY {
        match self {
            Self::User => HKEY_CURRENT_USER,
            Self::Machine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// The text called `name` under `path`, if there is one.
pub fn read(hive: Hive, path: &str, name: &str) -> Option<String> {
    let (path, name) = (wide(path), wide(name));
    let mut size = 0_u32;
    // SAFETY: both strings are NUL-terminated and outlive the call; only the size is read.
    let found = unsafe {
        RegGetValueW(
            hive.root(),
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if found != ERROR_SUCCESS {
        return None;
    }
    let mut text = vec![0_u16; (size as usize).div_ceil(2)];
    // SAFETY: as above, and `text` holds the `size` bytes the call may write.
    let read = unsafe {
        RegGetValueW(
            hive.root(),
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read != ERROR_SUCCESS {
        return None;
    }
    let end = text
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..end]))
}

/// Stores `text` as `name` under `path` in the user's hive, making the key if needed.
pub fn write(path: &str, name: &str, text: &str) -> Result<(), String> {
    let key = open(path)?;
    let name = wide(name);
    let data: Vec<u8> = wide(text)
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    // SAFETY: `key` is open for writing, `name` is NUL-terminated, `data` is a NUL-terminated UTF-16 string.
    checked(unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) })
}

/// Removes `name` under `path` in the user's hive; one that is not there counts as removed.
pub fn remove(path: &str, name: &str) -> Result<(), String> {
    let key = open(path)?;
    let name = wide(name);
    // SAFETY: `key` is open for writing and `name` is NUL-terminated.
    let result = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    checked(result)
}

/// An open registry key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegCreateKeyExW and is closed only here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(path: &str) -> Result<Key, String> {
    let path = wide(path);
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
    checked(result)?;
    Ok(Key(key))
}

fn checked(result: WIN32_ERROR) -> Result<(), String> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(windows::core::Error::from(result.to_hresult()).message())
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_can_be_written_read_and_removed() {
        let (path, name) = ("Software\\Cresmar\\DendriTest", "Registry test");
        write(path, name, "C:\\Dendri Test \u{00F1}\\dendri.exe").expect("the text is written");
        assert_eq!(
            read(Hive::User, path, name).as_deref(),
            Some("C:\\Dendri Test \u{00F1}\\dendri.exe")
        );
        remove(path, name).expect("the text is removed");
        assert_eq!(read(Hive::User, path, name), None);
        remove(path, name).expect("removing it twice is fine");
    }
}
