/*!
    Files the user hands to Dendri by dropping them on it. Tools may read and
    rename only these, and what is inside a folder that was handed over, so a
    page or a document cannot talk the model into opening anything else.
*/

mod office;
mod read;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub use read::{read, Pictures};

use crate::AgentError;

/// Most files listed from one folder.
const MOST_LISTED: usize = 200;

/// The files and folders handed over with the current request. Shared by the app and the tools.
#[derive(Debug, Clone, Default)]
pub struct Handed(Arc<Mutex<Vec<PathBuf>>>);

impl Handed {
    fn paths(&self) -> MutexGuard<'_, Vec<PathBuf>> {
        // A panic while holding the lock leaves a plain list behind, still safe to use.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Replaces what is handed over. A path that is not there is left out.
    pub fn set(&self, paths: impl IntoIterator<Item = PathBuf>) {
        *self.paths() = paths
            .into_iter()
            .filter_map(|path| path.canonicalize().ok())
            .collect();
    }

    /// Hands over more files, such as ones dropped while a task runs.
    pub fn add(&self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut held = self.paths();
        for path in paths
            .into_iter()
            .filter_map(|path| path.canonicalize().ok())
        {
            if !held.contains(&path) {
                held.push(path);
            }
        }
    }

    /// The real path of `path`, when the user handed it or a folder around it over.
    pub fn allowed(&self, path: &str) -> Result<PathBuf, AgentError> {
        let real = Path::new(path.trim())
            .canonicalize()
            .map_err(|error| AgentError::File(format!("{path} cannot be opened: {error}")))?;
        let given = self
            .paths()
            .iter()
            .any(|held| real == *held || (held.is_dir() && real.starts_with(held)));
        if given {
            Ok(real)
        } else {
            Err(AgentError::File(format!(
                "the user did not hand {path} over, so Dendri does not open it. Ask them to drop it on Dendri, or open it on the screen"
            )))
        }
    }

    /// Keeps a renamed file handed over under its new name.
    fn renamed(&self, from: &Path, to: &Path) {
        for held in self.paths().iter_mut() {
            if held == from {
                *held = to.to_path_buf();
            } else if let Ok(rest) = held.strip_prefix(from) {
                *held = to.join(rest);
            }
        }
    }
}

/// `path` the way people write it, without the prefix Windows gives a real path.
pub fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text
            .strip_prefix(r"\\?\")
            .map_or(text.clone(), str::to_owned),
    }
}

/// One line about a file: its path, what it is and its size.
pub fn describe(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(about) if about.is_dir() => format!("{} (folder)", shown(path)),
        Ok(about) => format!(
            "{} ({}, {})",
            shown(path),
            read::kind_of(path),
            size(about.len())
        ),
        Err(error) => format!("{} (cannot be opened: {error})", shown(path)),
    }
}

/// A size as people read it.
fn size(bytes: u64) -> String {
    const STEP: f64 = 1024.0;
    let mut amount = bytes as f64;
    for unit in ["bytes", "KB", "MB"] {
        if amount < STEP {
            return if unit == "bytes" {
                format!("{bytes} bytes")
            } else {
                format!("{amount:.1} {unit}")
            };
        }
        amount /= STEP;
    }
    format!("{amount:.1} GB")
}

/// What is in a folder, folders first, by name.
pub fn list(folder: &Path) -> Result<String, AgentError> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort_by_key(|path| {
        let name = path.file_name().map(|name| name.to_ascii_lowercase());
        (!path.is_dir(), name)
    });
    if entries.is_empty() {
        return Ok(format!("{} is empty.", shown(folder)));
    }
    let left_out = entries.len().saturating_sub(MOST_LISTED);
    let mut lines: Vec<String> = entries
        .iter()
        .take(MOST_LISTED)
        .map(|path| describe(path))
        .collect();
    if left_out > 0 {
        lines.push(format!("({left_out} more not listed.)"));
    }
    Ok(lines.join("\n"))
}

/// One file to rename: where it is and its new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub path: String,
    pub name: String,
}

/** Gives files new names in the folders they are in and says how each went.
Nothing is ever replaced: a name that is taken is refused. */
pub fn rename(handed: &Handed, renames: &[Rename]) -> Result<String, AgentError> {
    let mut lines = Vec::new();
    let mut failed = 0;
    for change in renames {
        match rename_one(handed, change) {
            Ok(new) => lines.push(format!("{} is now {}", change.path, shown(&new))),
            Err(error) => {
                failed += 1;
                lines.push(format!("{} was not renamed: {error}", change.path));
            }
        }
    }
    let text = lines.join("\n");
    if failed == renames.len() {
        return Err(AgentError::File(text));
    }
    Ok(text)
}

fn rename_one(handed: &Handed, change: &Rename) -> Result<PathBuf, AgentError> {
    let name = change.name.trim();
    if !is_file_name(name) {
        return Err(AgentError::File(format!("\"{name}\" is not a file name")));
    }
    let from = handed.allowed(&change.path)?;
    let to = from.with_file_name(name);
    // A name that differs only in its capitals is the same file on Windows, so it is not taken.
    let same_file = to.canonicalize().is_ok_and(|there| there == from);
    if to.exists() && !same_file {
        return Err(AgentError::File(format!(
            "there is already something named {name}"
        )));
    }
    std::fs::rename(&from, &to)?;
    handed.renamed(&from, &to);
    Ok(to)
}

/// Whether Windows takes `name` for a file, without a folder in it.
fn is_file_name(name: &str) -> bool {
    const NOT_ALLOWED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|character| character.is_control() || NOT_ALLOWED.contains(&character))
        && !RESERVED
            .iter()
            .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own for a test, removed when dropped.
    pub struct Scratch(pub PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("dendri-files-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).expect("the folder is made");
            Self(folder.canonicalize().expect("the folder is there"))
        }

        pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).expect("the folder is made");
            }
            std::fs::write(&path, bytes).expect("the file is written");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text(path: &Path) -> String {
        path.display().to_string()
    }

    #[test]
    fn only_what_was_handed_over_can_be_opened() {
        let scratch = Scratch::new("allowed");
        let given = scratch.file("given.txt", b"yes");
        let other = scratch.file("other.txt", b"no");
        let inside = scratch.file("folder/deep/inside.txt", b"yes");
        let handed = Handed::default();
        assert!(handed.allowed(&text(&given)).is_err());
        handed.set([given.clone(), scratch.0.join("missing.txt")]);
        assert!(handed.allowed(&text(&given)).is_ok());
        assert!(handed.allowed(&text(&other)).is_err());
        handed.add([scratch.0.join("folder"), given.clone()]);
        assert!(handed.allowed(&text(&inside)).is_ok());
        // A path that climbs out of the folder is judged by where it really leads.
        let climbing = scratch.0.join("folder/../other.txt");
        assert!(handed.allowed(&text(&climbing)).is_err());
        handed.set([]);
        assert!(handed.allowed(&text(&inside)).is_err());
    }

    #[test]
    fn files_are_renamed_without_replacing_anything() {
        let scratch = Scratch::new("rename");
        let first = scratch.file("a.txt", b"a");
        let second = scratch.file("b.txt", b"b");
        let handed = Handed::default();
        handed.set([first.clone(), second.clone()]);
        let change = |path: &Path, name: &str| Rename {
            path: text(path),
            name: name.to_owned(),
        };
        let said = rename(
            &handed,
            &[
                change(&first, "2026 invoice.txt"),
                change(&second, "2026 invoice.txt"),
            ],
        )
        .expect("one of them worked");
        assert!(said.contains("is now"), "{said}");
        assert!(said.contains("already something named"), "{said}");
        let renamed = scratch.0.join("2026 invoice.txt");
        assert_eq!(std::fs::read(&renamed).expect("it is there"), b"a");
        assert_eq!(std::fs::read(&second).expect("it is untouched"), b"b");
        // It is still handed over, under its new name.
        assert!(handed.allowed(&text(&renamed)).is_ok());
        assert!(rename(&handed, &[change(&second, "../b.txt")]).is_err());
    }

    #[test]
    fn names_windows_refuses_are_refused_first() {
        for good in ["a.txt", "Mga resibo 2026", ".hidden", "console.log"] {
            assert!(is_file_name(good), "{good}");
        }
        for bad in [
            "", ".", "..", "a/b", "a\\b", "what?", "end.", "nul", "CON.txt", "a\nb",
        ] {
            assert!(!is_file_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_folder_lists_its_folders_first_and_sizes_read_well() {
        let scratch = Scratch::new("list");
        scratch.file("b.txt", b"12345");
        scratch.file("Z/inside.txt", b"");
        let listed = list(&scratch.0).expect("the folder is there");
        let lines: Vec<&str> = listed.lines().collect();
        assert!(lines[0].ends_with("Z (folder)"), "{listed}");
        assert!(lines[1].ends_with("b.txt (text, 5 bytes)"), "{listed}");
        assert_eq!(size(1023), "1023 bytes");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn a_real_windows_path_is_shown_the_way_people_write_it() {
        assert_eq!(shown(Path::new(r"\\?\C:\a\b.txt")), r"C:\a\b.txt");
        assert_eq!(shown(Path::new(r"\\?\UNC\nas\b.txt")), r"\\nas\b.txt");
        assert_eq!(shown(Path::new("/home/a")), "/home/a");
    }
}
