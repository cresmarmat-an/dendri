/*!
    The text the user has selected in whatever app they are in. Windows' own
    accessibility interface says what it is in most apps. In the rest Dendri
    presses Ctrl+Insert, reads the clipboard and puts back what was there. That
    copies wherever Ctrl+C does, and in a terminal it never stops what is running.

    Password boxes, password managers and private browser windows are left
    alone.
*/

use dendri_core::i18n::t;
use dendri_core::tr;

/// Longest selection taken, in characters.
pub const LONGEST: usize = 40_000;

/// Selected text and the app it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub text: String,
    /// The program's name, such as "chrome"; empty when it is not known.
    pub program: String,
}

/// Why there is nothing to work with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoSelection {
    #[error("Select some text first, then press the shortcut again.")]
    Nothing,
    #[error("Dendri leaves this window alone because it is {0}.")]
    Private(&'static str),
    #[error("Dendri leaves password boxes alone.")]
    Password,
    #[error("Dendri can take selected text on Windows only so far.")]
    Unsupported,
}

impl NoSelection {
    /// The reason in the language in use.
    pub fn message(&self) -> String {
        match self {
            Self::Private(what) => {
                tr!("Dendri leaves this window alone because it is {}.", t(what))
            }
            other => t(&other.to_string()).to_owned(),
        }
    }
}

/** The selected text. It may wait for the user to let go of the shortcut, so
call it away from the interface's thread. `shielded` is the privacy shield. */
pub fn selected(shielded: bool) -> Result<Selection, NoSelection> {
    let (program, title) = crate::system::front_window().unwrap_or_default();
    if shielded {
        if let Some(reason) = crate::system::private_window(&program, &title) {
            return Err(NoSelection::Private(reason));
        }
    }
    let text = imp::selected()?;
    if text.trim().is_empty() {
        return Err(NoSelection::Nothing);
    }
    Ok(Selection {
        text: text.chars().take(LONGEST).collect(),
        program,
    })
}

#[cfg(windows)]
mod imp {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
        GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };

    use super::{NoSelection, LONGEST};
    use crate::reach::Reach;
    use crate::{Desktop, Key};

    /// The clipboard format of Unicode text.
    const UNICODE_TEXT: u32 = 13;
    /** Formats whose data is a graphics handle rather than memory: a bitmap, a
    metafile, a palette and an enhanced metafile. Windows makes a bitmap again
    from the memory formats beside it. */
    const HANDLE_FORMATS: [u32; 4] = [2, 3, 9, 14];
    /// Formats only their owner can draw or free.
    const OWNER_FORMATS: std::ops::RangeInclusive<u32> = 0x80..=0x8E;
    const GRAPHICS_FORMATS: std::ops::RangeInclusive<u32> = 0x300..=0x3FF;
    /// More than this on the clipboard is not copied to be put back, so nothing is pressed.
    const MOST_KEPT: usize = 64 * 1024 * 1024;
    /// How long another app may keep the clipboard open.
    const CLIPBOARD_WAIT: Duration = Duration::from_millis(500);
    /// How long the user may take to let go of the shortcut.
    const RELEASE_WAIT: Duration = Duration::from_secs(2);
    /// How long an app may take to copy.
    const COPY_WAIT: Duration = Duration::from_millis(700);
    const POLL: Duration = Duration::from_millis(15);
    /// How long the accessibility interface may take, in milliseconds.
    const ANSWER_WAIT: u32 = 1_500;

    pub fn selected() -> Result<String, NoSelection> {
        let reach = Reach::new(ANSWER_WAIT);
        if reach.is_password(None) {
            return Err(NoSelection::Password);
        }
        if let Some(text) = reach.selected_text(LONGEST) {
            if !text.trim().is_empty() {
                return Ok(text);
            }
        }
        copied().ok_or(NoSelection::Nothing)
    }

    /// What a copy puts on the clipboard, which is then put back as it was.
    fn copied() -> Option<String> {
        if !wait_for(RELEASE_WAIT, || !shortcut_keys_down()) {
            return None;
        }
        let before = {
            let _open = Clipboard::open()?;
            contents()?
        };
        // SAFETY: plain query with no pointers.
        let count = || unsafe { GetClipboardSequenceNumber() };
        let untouched = count();
        let pressed = Desktop::new()
            .and_then(|mut desktop| desktop.press_combo(&[Key::Control, Key::Insert]));
        if let Err(error) = pressed {
            tracing::warn!(%error, "could not copy the selection");
            return None;
        }
        if !wait_for(COPY_WAIT, || count() != untouched) {
            return None;
        }
        let _open = Clipboard::open()?;
        let text = clipboard_text();
        put_back(&before);
        text
    }

    /// Asks `done` until it says yes; whether it did within `longest`.
    fn wait_for(longest: Duration, done: impl Fn() -> bool) -> bool {
        let started = Instant::now();
        while !done() {
            if started.elapsed() >= longest {
                return false;
            }
            sleep(POLL);
        }
        true
    }

    fn shortcut_keys_down() -> bool {
        [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            // SAFETY: plain query; the top bit says the key is down now.
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
    }

    /// The clipboard while it is open, closed when dropped.
    struct Clipboard;

    impl Clipboard {
        fn open() -> Option<Self> {
            // SAFETY: no window owns it; closed in `Drop`.
            wait_for(CLIPBOARD_WAIT, || unsafe { OpenClipboard(None) }.is_ok()).then_some(Self)
        }
    }

    impl Drop for Clipboard {
        fn drop(&mut self) {
            // SAFETY: this value exists only while the clipboard is open.
            if let Err(error) = unsafe { CloseClipboard() } {
                tracing::warn!(%error, "could not close the clipboard");
            }
        }
    }

    /// One thing on the clipboard: its format and its bytes.
    type Held = (u32, Vec<u8>);

    /// Everything on the open clipboard, or nothing when it is too much to copy.
    fn contents() -> Option<Vec<Held>> {
        let mut held = Vec::new();
        let mut total = 0;
        let mut format = 0;
        loop {
            // SAFETY: the clipboard is open; 0 starts the list and 0 ends it.
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                return Some(held);
            }
            if HANDLE_FORMATS.contains(&format)
                || OWNER_FORMATS.contains(&format)
                || GRAPHICS_FORMATS.contains(&format)
            {
                continue;
            }
            let Some(bytes) = bytes_of(format) else {
                continue;
            };
            total += bytes.len();
            if total > MOST_KEPT {
                tracing::info!("the clipboard holds too much to put back, so it is left alone");
                return None;
            }
            held.push((format, bytes));
        }
    }

    /// The bytes the open clipboard holds in `format`.
    fn bytes_of(format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open; it keeps ownership of the memory.
        let memory = HGLOBAL(unsafe { GetClipboardData(format) }.ok()?.0);
        // SAFETY: `memory` is the clipboard's own block; the lock is undone below.
        let (size, start) = unsafe { (GlobalSize(memory), GlobalLock(memory)) };
        if start.is_null() {
            return None;
        }
        // SAFETY: the locked block is `size` bytes long.
        let bytes = unsafe { std::slice::from_raw_parts(start.cast::<u8>(), size) }.to_vec();
        // SAFETY: undoes the lock above; its error only says the block is unlocked now.
        let _ = unsafe { GlobalUnlock(memory) };
        Some(bytes)
    }

    fn clipboard_text() -> Option<String> {
        let units: Vec<u16> = bytes_of(UNICODE_TEXT)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// Replaces what is on the open clipboard with `held`.
    fn put_back(held: &[Held]) {
        // SAFETY: the clipboard is open.
        if let Err(error) = unsafe { EmptyClipboard() } {
            tracing::warn!(%error, "could not put the clipboard back");
            return;
        }
        for (format, bytes) in held {
            if !put(*format, bytes) {
                tracing::warn!(format, "part of the clipboard could not be put back");
            }
        }
    }

    fn put(format: u32, bytes: &[u8]) -> bool {
        // SAFETY: a new block, freed below unless the clipboard takes it.
        let Ok(memory) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }) else {
            return false;
        };
        // SAFETY: the block was just made and is at least as long as `bytes`.
        let filled = unsafe {
            let start = GlobalLock(memory);
            if start.is_null() {
                false
            } else {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), start.cast::<u8>(), bytes.len());
                // Its error only says the block is unlocked now.
                let _ = GlobalUnlock(memory);
                true
            }
        };
        // SAFETY: on success the clipboard owns the block from here on.
        if filled && unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }.is_ok() {
            return true;
        }
        // SAFETY: the clipboard did not take the block, so it is still ours.
        let _ = unsafe { GlobalFree(Some(memory)) };
        false
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /** What was on the clipboard comes back byte for byte. It uses the real
        clipboard, so it first keeps what is there and puts that back last. */
        #[test]
        fn the_clipboard_comes_back_as_it_was() {
            let Some(_open) = Clipboard::open() else {
                return;
            };
            let Some(real) = contents() else {
                return;
            };
            let text: Vec<u8> = "caf\u{00E9}\0"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            put_back(&[(UNICODE_TEXT, text)]);
            assert_eq!(clipboard_text().as_deref(), Some("caf\u{00E9}"));
            let kept = contents().expect("a little text fits");
            put_back(&[]);
            assert_eq!(clipboard_text(), None);
            put_back(&kept);
            assert_eq!(clipboard_text().as_deref(), Some("caf\u{00E9}"));
            put_back(&real);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::NoSelection;

    pub fn selected() -> Result<String, NoSelection> {
        Err(NoSelection::Unsupported)
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn it_says_plainly_when_the_system_cannot() {
        assert_eq!(selected(true), Err(NoSelection::Unsupported));
    }
}
