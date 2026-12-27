/*!
    What Dendri keeps for good, in one SQLite file on this computer: notes about
    the user, the running conversation and every task it worked on. Words in it
    are indexed, so finding something from last year takes no longer than
    finding something from today.

    Every change is written whole or not at all, also when the computer loses
    power in the middle. What is deleted is overwritten in the file, not only
    marked as gone.

    `memory`, `history` and `tasks` each own their tables here. `Archive` is a
    cheap handle; every clone shares the same file.
*/

mod earlier;
mod schema;
#[cfg(test)]
mod speed;
pub mod tasks;
mod words;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension};

pub use earlier::EarlierFiles;
pub(crate) use words::{all_of, any_of};

/// How long to wait for another program that has the file open, such as a backup.
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// Why something could not be read or kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArchiveError(String);

impl From<rusqlite::Error> for ArchiveError {
    fn from(error: rusqlite::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<serde_json::Error> for ArchiveError {
    fn from(error: serde_json::Error) -> Self {
        Self(error.to_string())
    }
}

struct Inner {
    connection: Connection,
    /// Whether it is kept in a file, rather than only until Dendri closes.
    lasts: bool,
    /// What earlier versions left, deleted along with what came from it.
    earlier: EarlierFiles,
    /// Where a damaged file waits after a new one was started, if one ever did.
    damaged: Option<PathBuf>,
    /// Counts changes, so a page knows when what it read is out of date.
    revision: u64,
}

/// The file everything lasting is kept in.
#[derive(Clone)]
pub struct Archive(Arc<Mutex<Inner>>);

impl Archive {
    /** Opens the file at `path`, making it when there is none, and takes over
    what `earlier` versions kept in files of their own. A damaged file is set
    aside and a new one started, so Dendri still opens. */
    pub fn open(path: &Path, earlier: &EarlierFiles) -> Result<Self, ArchiveError> {
        let mut connection = match connect(path) {
            Ok(connection) => connection,
            Err(error) if is_damaged(&error) => {
                set_aside(path)?;
                tracing::warn!(%error, "the archive was damaged, so a new one was started");
                connect(path)?
            }
            Err(error) => return Err(error.into()),
        };
        earlier.take_over(&mut connection)?;
        Ok(Self::with(Inner {
            connection,
            lasts: true,
            earlier: earlier.clone(),
            damaged: Some(damaged_name(path)),
            revision: 0,
        }))
    }

    /// An archive that lives only in this process, for tests and for when the file cannot be opened.
    pub fn in_memory() -> Result<Self, ArchiveError> {
        let mut connection = Connection::open_in_memory()?;
        prepare(&mut connection)?;
        Ok(Self::with(Inner {
            connection,
            lasts: false,
            earlier: EarlierFiles::none(),
            damaged: None,
            revision: 0,
        }))
    }

    fn with(inner: Inner) -> Self {
        Self(Arc::new(Mutex::new(inner)))
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        // A panic drops its transaction, which undoes it, so the file is still whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads with `read`.
    pub(crate) fn read<R>(
        &self,
        read: impl FnOnce(&Connection) -> Result<R, ArchiveError>,
    ) -> Result<R, ArchiveError> {
        read(&self.inner().connection)
    }

    /// Changes what is kept with `change`: all of it, or none when any part fails.
    pub(crate) fn change<R>(
        &self,
        change: impl FnOnce(&Connection) -> Result<R, ArchiveError>,
    ) -> Result<R, ArchiveError> {
        let mut inner = self.inner();
        let transaction = inner.connection.transaction()?;
        let result = change(&transaction)?;
        transaction.commit()?;
        inner.revision += 1;
        Ok(result)
    }

    /** Deletes with `delete`, then empties the log SQLite writes ahead of the
    file, which would hold the deleted text a while longer. A damaged file that
    was set aside may hold it too and cannot be searched, so it goes as a whole. */
    pub(crate) fn delete<R>(
        &self,
        delete: impl FnOnce(&Connection) -> Result<R, ArchiveError>,
    ) -> Result<R, ArchiveError> {
        let result = self.change(delete)?;
        let inner = self.inner();
        inner
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        if let Some(damaged) = &inner.damaged {
            remove_if_there(damaged).map_err(|error| ArchiveError(error.to_string()))?;
        }
        Ok(result)
    }

    /// What earlier versions left behind.
    pub(crate) fn earlier(&self) -> EarlierFiles {
        self.inner().earlier.clone()
    }

    /// Changes each time something is kept, changed or deleted.
    pub fn revision(&self) -> u64 {
        self.inner().revision
    }

    /// The size of everything kept, in bytes.
    pub fn size(&self) -> Result<u64, ArchiveError> {
        self.read(|connection| {
            let count = |what: &str| -> Result<i64, rusqlite::Error> {
                connection.pragma_query_value(None, what, |row| row.get(0))
            };
            let bytes = count("page_count")? * count("page_size")?;
            Ok(u64::try_from(bytes).unwrap_or_default())
        })
    }

    /// Whether it is kept in a file, rather than only until Dendri closes.
    pub fn lasts(&self) -> bool {
        self.inner().lasts
    }
}

/// A named value, such as whether learning is on.
pub(crate) fn setting(connection: &Connection, name: &str) -> Result<Option<String>, ArchiveError> {
    let value = connection
        .prepare_cached("SELECT value FROM settings WHERE name = ?1")?
        .query_row([name], |row| row.get(0))
        .optional()?;
    Ok(value)
}

pub(crate) fn set_setting(
    connection: &Connection,
    name: &str,
    value: &str,
) -> Result<(), ArchiveError> {
    connection
        .prepare_cached(
            "INSERT INTO settings (name, value) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
        )?
        .execute([name, value])?;
    Ok(())
}

fn connect(path: &Path) -> Result<Connection, rusqlite::Error> {
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    prepare(&mut connection)?;
    Ok(connection)
}

fn prepare(connection: &mut Connection) -> Result<(), rusqlite::Error> {
    connection.busy_timeout(BUSY_WAIT)?;
    /* The file shrinks when things are deleted, deleted text is overwritten,
    and changes go to a log first, so a crash never leaves half of one. */
    connection.pragma_update(None, "auto_vacuum", "FULL")?;
    connection.pragma_update(None, "secure_delete", true)?;
    connection.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    schema::bring_up_to_date(connection)
}

fn is_damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn damaged_name(path: &Path) -> PathBuf {
    path.with_extension("damaged.db")
}

/// Moves a damaged file out of the way, so nothing in it is overwritten.
fn set_aside(path: &Path) -> Result<(), ArchiveError> {
    std::fs::rename(path, damaged_name(path)).map_err(|error| ArchiveError(error.to_string()))?;
    // They belong to the damaged file; beside a new one they would damage that too.
    for ending in ["-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        remove_if_there(Path::new(&name)).map_err(|error| ArchiveError(error.to_string()))?;
    }
    Ok(())
}

pub(crate) fn remove_if_there(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    /// A folder of its own for one test, removed when dropped.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("dendri-archive-{name}-{}", std::process::id()));
            // Left over from a run that was stopped.
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).expect("the folder is made");
            Self(folder)
        }

        pub fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        /// Whether any file in the folder holds `text`, however it got there.
        pub fn holds(&self, text: &str) -> bool {
            holds(&self.0, text.as_bytes())
        }
    }

    fn holds(folder: &std::path::Path, wanted: &[u8]) -> bool {
        std::fs::read_dir(folder)
            .expect("the folder is there")
            .flatten()
            .any(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    return holds(&path, wanted);
                }
                let bytes = std::fs::read(&path).expect("the file can be read");
                bytes.windows(wanted.len()).any(|part| part == wanted)
            })
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::Folder;
    use super::*;

    fn open(folder: &Folder) -> Archive {
        Archive::open(&folder.file("dendri.db"), &EarlierFiles::none()).expect("the archive opens")
    }

    fn keep(archive: &Archive, value: &str) -> Result<(), ArchiveError> {
        archive.change(|connection| set_setting(connection, "test", value))
    }

    fn kept(archive: &Archive) -> Option<String> {
        archive
            .read(|connection| setting(connection, "test"))
            .expect("it can be read")
    }

    #[test]
    fn what_is_kept_lasts_and_a_failed_change_keeps_nothing() {
        let folder = Folder::new("lasts");
        let archive = open(&folder);
        keep(&archive, "one").expect("kept");
        let before = archive.revision();
        let failed: Result<(), ArchiveError> = archive.change(|connection| {
            set_setting(connection, "test", "two")?;
            Err(ArchiveError("the rest did not work".into()))
        });
        assert!(failed.is_err());
        assert_eq!(kept(&archive).as_deref(), Some("one"));
        assert_eq!(archive.revision(), before);
        drop(archive);
        let again = open(&folder);
        assert_eq!(kept(&again).as_deref(), Some("one"));
        assert!(again.lasts());
        assert!(again.size().expect("a size") > 0);
    }

    /// A copy of the files as they are mid-run is what a crash or a power cut leaves behind.
    #[test]
    fn a_crash_loses_nothing_that_was_kept() {
        let folder = Folder::new("crash");
        let archive = open(&folder);
        for index in 0..50 {
            keep(&archive, &format!("value {index}")).expect("kept");
        }
        let after = Folder::new("crash-after");
        for name in ["dendri.db", "dendri.db-wal"] {
            std::fs::copy(folder.file(name), after.file(name)).expect("the file is copied");
        }
        assert_eq!(kept(&open(&after)).as_deref(), Some("value 49"));

        // A log cut off in the middle of its last change still gives the one before.
        let cut = Folder::new("crash-cut");
        std::fs::copy(folder.file("dendri.db"), cut.file("dendri.db")).expect("copied");
        let log = std::fs::read(folder.file("dendri.db-wal")).expect("the log is there");
        std::fs::write(cut.file("dendri.db-wal"), &log[..log.len() - 100]).expect("written");
        assert_eq!(kept(&open(&cut)).as_deref(), Some("value 48"));
    }

    #[test]
    fn two_programs_can_have_it_open_at_once() {
        let folder = Folder::new("twice");
        let (first, second) = (open(&folder), open(&folder));
        std::thread::scope(|scope| {
            for archive in [&first, &second] {
                scope.spawn(move || {
                    for index in 0..50 {
                        keep(archive, &format!("value {index}")).expect("it waits its turn");
                    }
                });
            }
        });
        assert_eq!(kept(&first), kept(&second));
        let sound: String = first
            .read(|connection| {
                Ok(connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?)
            })
            .expect("it can be checked");
        assert_eq!(sound, "ok");
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_a_new_one_started() {
        let folder = Folder::new("damaged");
        std::fs::write(
            folder.file("dendri.db"),
            "not a database at all, ".repeat(50),
        )
        .expect("written");
        let archive = open(&folder);
        keep(&archive, "fresh").expect("the new one works");
        assert!(folder.file("dendri.damaged.db").exists());
        archive
            .delete(|connection| set_setting(connection, "test", ""))
            .expect("deleted");
        assert!(!folder.holds("not a database"));
    }

    #[test]
    fn a_folder_that_is_not_there_is_an_error_not_a_crash() {
        let folder = Folder::new("missing");
        let nowhere = folder.file("gone").join("dendri.db");
        assert!(Archive::open(&nowhere, &EarlierFiles::none()).is_err());
        assert!(!Archive::in_memory().expect("always works").lasts());
    }
}
