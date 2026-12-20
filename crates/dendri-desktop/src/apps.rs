/*!
    Opens installed apps by name, the way the Start menu's search does. The
    list comes from Windows' Applications folder (`shell:AppsFolder`), which
    holds every app on the Start menu: classic programs and Store apps alike.
    An app opens through its entry there, so it starts the same way as when
    the user clicks it. A name the list lacks is handed to the shell as it is,
    which still opens programs Windows knows by name, such as `notepad`.
*/

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::DesktopError;

/** How long a read of the app list is reused. Reading it takes a moment, and
a request that finds an app and then opens it reads it twice. */
const LIST_KEPT_FOR: Duration = Duration::from_secs(30);

/// The last app list and when it was read.
static LIST: Mutex<Option<(Instant, Vec<App>)>> = Mutex::new(None);

/// An app the Start menu lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The name the Start menu shows, such as "Google Chrome".
    pub name: String,
    /// Its entry in the Applications folder, which opens it.
    id: String,
}

/// Words that mark an entry that is not the app itself, such as its uninstaller.
const NOT_THE_APP: &[&str] = &["uninstall", "uninstaller"];
/// Words people add to an app's name that the name does not have.
const FILLER: &[&str] = &["the", "my", "app", "application", "program"];

/** Every app the Start menu lists, read again once the last read is
`LIST_KEPT_FOR` old. Empty where the system has no such list. */
pub fn installed() -> Result<Vec<App>, DesktopError> {
    let mut kept = LIST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((read_at, apps)) = kept.as_ref() {
        if read_at.elapsed() < LIST_KEPT_FOR {
            return Ok(apps.clone());
        }
    }
    let apps = imp::installed()?;
    *kept = Some((Instant::now(), apps.clone()));
    Ok(apps)
}

/// The installed app that best fits `name`, if the Start menu lists one.
pub fn find(name: &str) -> Result<Option<App>, DesktopError> {
    Ok(best_match(&installed()?, name).cloned())
}

/** Opens the app that best fits `name` and returns the name it goes by, or
the name as given when Windows opened it without a Start menu entry. */
pub fn open(name: &str) -> Result<String, DesktopError> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return Err(DesktopError::Launch("no app named".into()));
    }
    let found = find(wanted).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not list installed apps; trying the name as it is");
        None
    });
    match found {
        Some(app) => {
            imp::open_entry(&app.id)?;
            Ok(app.name)
        }
        None => {
            imp::open_by_name(wanted)?;
            Ok(wanted.to_owned())
        }
    }
}

/** The app whose name fits `wanted` best: the same name, then a name that
starts with it, then one with all its words, then one that contains it. Of
equal fits the shortest name wins, so "word" finds Word before WordPad. */
pub fn best_match<'a>(apps: &'a [App], wanted: &str) -> Option<&'a App> {
    let wanted = normalized(wanted, true);
    if wanted.is_empty() {
        return None;
    }
    let words: Vec<&str> = wanted.split(' ').collect();
    apps.iter()
        .filter_map(|app| {
            let name = normalized(&app.name, false);
            if name.split(' ').any(|word| NOT_THE_APP.contains(&word)) {
                return None;
            }
            let name_words: Vec<&str> = name.split(' ').collect();
            let fit = if name == wanted {
                0
            } else if name.starts_with(&format!("{wanted} ")) {
                1
            } else if words.iter().all(|word| name_words.contains(word)) {
                2
            } else if name.contains(&wanted) {
                3
            } else {
                return None;
            };
            Some((fit, name.len(), app))
        })
        .min_by_key(|(fit, length, _)| (*fit, *length))
        .map(|(_, _, app)| app)
}

/** Lowercase words without punctuation, keeping `+` and `#` as in "Notepad++"
and "C#"; for what the user said, without filler words too. */
fn normalized(text: &str, drop_filler: bool) -> String {
    text.to_lowercase()
        .split(|character: char| !(character.is_alphanumeric() || matches!(character, '+' | '#')))
        .filter(|word| !word.is_empty())
        .filter(|word| !(drop_filler && FILLER.contains(word)))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
mod imp {
    use windows::core::{w, HSTRING, PWSTR};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem,
        ShellExecuteW, KF_FLAG_DEFAULT, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use super::App;
    use crate::DesktopError;

    /// ShellExecute returns a value above this on success.
    const SHELL_OK_ABOVE: isize = 32;
    /// Where an Applications folder entry is opened from.
    const APPS_FOLDER: &str = "shell:AppsFolder\\";

    /** Shell objects want a single-threaded apartment, which the caller's
    thread may not be, so each call gets a short-lived thread of its own. */
    fn on_shell_thread<T: Send + 'static>(
        work: impl FnOnce() -> Result<T, DesktopError> + Send + 'static,
    ) -> Result<T, DesktopError> {
        std::thread::spawn(move || {
            // SAFETY: called once on this new thread; balanced below when it succeeds.
            let initialized =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                    .is_ok();
            let result = work();
            if initialized {
                // SAFETY: balances the successful CoInitializeEx on this same thread.
                unsafe { CoUninitialize() };
            }
            result
        })
        .join()
        .map_err(|_| DesktopError::Launch("the app list could not be read".into()))?
    }

    pub fn installed() -> Result<Vec<App>, DesktopError> {
        on_shell_thread(|| {
            let failed = |error: windows::core::Error| {
                DesktopError::Launch(format!("could not read the Start menu's apps: {error}"))
            };
            /* SAFETY: plain shell calls on a thread with COM initialized; every returned
            interface is reference counted and released when dropped. */
            let entries: IEnumShellItems = unsafe {
                let folder: IShellItem =
                    SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
                        .map_err(failed)?;
                folder
                    .BindToHandler(None, &BHID_EnumItems)
                    .map_err(failed)?
            };
            let mut apps = Vec::new();
            loop {
                let mut slot = [None];
                let mut fetched = 0u32;
                // SAFETY: `slot` has room for the one item asked for and `fetched` outlives the call.
                let next = unsafe { entries.Next(&mut slot, Some(&mut fetched)) };
                if next.is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = slot[0].take() else { break };
                let name = display_name(&item, SIGDN_NORMALDISPLAY);
                let id = display_name(&item, SIGDN_PARENTRELATIVEPARSING);
                if let (Some(name), Some(id)) = (name, id) {
                    apps.push(App { name, id });
                }
            }
            Ok(apps)
        })
    }

    /// One of an item's names, copied out of the buffer the shell allocated for it.
    fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
        // SAFETY: on success the shell hands over a buffer that is ours to free.
        let raw: PWSTR = unsafe { item.GetDisplayName(kind) }.ok()?;
        // SAFETY: the buffer holds a terminated wide string until it is freed below.
        let text = unsafe { raw.to_string() }.ok();
        // SAFETY: frees the buffer the shell allocated with CoTaskMemAlloc, exactly once.
        unsafe { CoTaskMemFree(Some(raw.0 as *const _)) };
        text.filter(|text| !text.trim().is_empty())
    }

    pub fn open_entry(id: &str) -> Result<(), DesktopError> {
        open_by_name(&format!("{APPS_FOLDER}{id}"))
    }

    pub fn open_by_name(target: &str) -> Result<(), DesktopError> {
        let target = target.to_owned();
        on_shell_thread(move || {
            let wide = HSTRING::from(target.as_str());
            // SAFETY: every string outlives the call and no window handle is passed.
            let result =
                unsafe { ShellExecuteW(None, w!("open"), &wide, None, None, SW_SHOWNORMAL) };
            if result.0 as isize > SHELL_OK_ABOVE {
                Ok(())
            } else {
                Err(DesktopError::Launch(format!(
                    "Windows could not open {target} (code {})",
                    result.0 as isize
                )))
            }
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use super::App;
    use crate::DesktopError;

    /// Only Windows keeps one list of installed apps that Dendri reads.
    pub fn installed() -> Result<Vec<App>, DesktopError> {
        Ok(Vec::new())
    }

    pub fn open_entry(id: &str) -> Result<(), DesktopError> {
        open_by_name(id)
    }

    pub fn open_by_name(target: &str) -> Result<(), DesktopError> {
        Err(DesktopError::Launch(format!(
            "opening apps by name works on Windows; open {target} yourself"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps(names: &[&str]) -> Vec<App> {
        names
            .iter()
            .map(|name| App {
                name: (*name).to_owned(),
                id: format!("id of {name}"),
            })
            .collect()
    }

    fn pick<'a>(list: &'a [App], wanted: &str) -> Option<&'a str> {
        best_match(list, wanted).map(|app| app.name.as_str())
    }

    #[test]
    fn the_closest_name_wins() {
        let list = apps(&[
            "Google Chrome",
            "Word",
            "WordPad",
            "Notepad",
            "Notepad++",
            "Uninstall Notepad++",
            "Visual Studio Code",
            "Spotify",
        ]);
        assert_eq!(pick(&list, "word"), Some("Word"));
        assert_eq!(pick(&list, "chrome"), Some("Google Chrome"));
        assert_eq!(pick(&list, "Notepad"), Some("Notepad"));
        assert_eq!(pick(&list, "the Spotify app"), Some("Spotify"));
        assert_eq!(pick(&list, "studio code"), Some("Visual Studio Code"));
        assert_eq!(pick(&list, "notepad++"), Some("Notepad++"));
        assert_eq!(pick(&list, "photoshop"), None);
        assert_eq!(pick(&list, "the app"), None);
        assert_eq!(pick(&[], "word"), None);
    }

    #[test]
    fn uninstallers_are_never_picked() {
        let list = apps(&["Uninstall Zoom"]);
        assert_eq!(pick(&list, "zoom"), None);
    }
}
