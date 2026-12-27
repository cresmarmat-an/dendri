/*!
    Takes over what Dendri 0.1.1 and earlier kept in files of their own: the
    notes in `memory.json` and the conversation in `conversation.json`. Each is
    copied whole or not at all, and the file then waits in a backup folder for a
    while in case something went wrong. Deleting what came from it deletes the
    backup too.
*/

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use super::{remove_if_there, set_setting, setting, ArchiveError};

/// How long a file that was taken over is kept as a backup.
const BACKUP_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// What a file that cannot be read ends in once it is set aside.
const UNREADABLE: &str = "unreadable.json";

/// Copies what `text`, a file's content, holds into the archive; false when it cannot be understood.
type TakeIn = fn(&Connection, &str) -> Result<bool, ArchiveError>;

/// Where earlier versions kept things, and where those files wait as a backup.
#[derive(Debug, Clone, Default)]
pub struct EarlierFiles {
    pub notes: Option<PathBuf>,
    pub conversation: Option<PathBuf>,
    pub backup: Option<PathBuf>,
}

impl EarlierFiles {
    /// No earlier files to look for.
    pub fn none() -> Self {
        Self::default()
    }

    /// Copies each file that is there into the archive and moves it to the backup folder.
    pub(super) fn take_over(&self, connection: &mut Connection) -> Result<(), ArchiveError> {
        let files: [(&Option<PathBuf>, TakeIn); 2] = [
            (&self.notes, crate::memory::take_in),
            (&self.conversation, crate::history::take_in),
        ];
        for (file, take_in) in files {
            if let Some(file) = file {
                self.take_over_one(connection, file, take_in)?;
            }
        }
        self.drop_old_backups();
        Ok(())
    }

    fn take_over_one(
        &self,
        connection: &mut Connection,
        file: &Path,
        take_in: TakeIn,
    ) -> Result<(), ArchiveError> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                tracing::warn!(%error, file = %file.display(), "could not read a file from an earlier version");
                return Ok(());
            }
        };
        let name = format!("taken over: {}", file_name(file));
        let stamp = stamp(file);
        let transaction = connection.transaction()?;
        // A file that could not be moved away last time is not copied again, or deleted notes would return.
        if setting(&transaction, &name)?.as_deref() != Some(stamp.as_str()) {
            if !take_in(&transaction, &text)? {
                drop(transaction);
                tracing::warn!(file = %file.display(), "a file from an earlier version is damaged and was set aside");
                move_to(file, &file.with_extension(UNREADABLE));
                return Ok(());
            }
            set_setting(&transaction, &name, &stamp)?;
        }
        transaction.commit()?;
        tracing::info!(file = %file.display(), "took over a file from an earlier version");
        if let Some(backup) = self.backup_of(file) {
            move_to(file, &backup);
        }
        Ok(())
    }

    fn backup_of(&self, file: &Path) -> Option<PathBuf> {
        let folder = self.backup.as_ref()?;
        Some(folder.join(file.file_name()?))
    }

    fn drop_old_backups(&self) {
        for file in [&self.notes, &self.conversation].into_iter().flatten() {
            let Some(backup) = self.backup_of(file) else {
                continue;
            };
            let old = std::fs::metadata(&backup)
                .and_then(|about| about.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > BACKUP_FOR));
            if old {
                forget(&backup);
            }
        }
    }

    /// Deletes what is left of the notes from an earlier version.
    pub(crate) fn forget_notes(&self) {
        self.forget_file(self.notes.as_deref());
    }

    /// Deletes what is left of the conversation from an earlier version.
    pub(crate) fn forget_conversation(&self) {
        self.forget_file(self.conversation.as_deref());
    }

    fn forget_file(&self, file: Option<&Path>) {
        let Some(file) = file else {
            return;
        };
        forget(file);
        forget(&file.with_extension(UNREADABLE));
        if let Some(backup) = self.backup_of(file) {
            forget(&backup);
        }
    }
}

fn file_name(file: &Path) -> String {
    file.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// When `file` was last written, to know it again.
fn stamp(file: &Path) -> String {
    std::fs::metadata(file)
        .and_then(|about| about.modified())
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or_else(String::new, |since| since.as_millis().to_string())
}

/** Moves `file` to `to` and marks it as moved now, so a backup's days count
from the move and not from the last time it was written. */
fn move_to(file: &Path, to: &Path) {
    let moved = to
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(file, to))
        .and_then(|()| std::fs::File::options().append(true).open(to))
        .and_then(|moved| moved.set_modified(SystemTime::now()));
    if let Err(error) = moved {
        tracing::warn!(%error, file = %file.display(), "could not move a file from an earlier version");
    }
}

fn forget(file: &Path) {
    if let Err(error) = remove_if_there(file) {
        tracing::warn!(%error, file = %file.display(), "could not delete a file from an earlier version");
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Folder;
    use super::super::Archive;
    use super::*;
    use crate::{History, Memory};

    const NOTES: &str = r#"{"enabled": false, "next_id": 9, "notes": [
        {"id": 3, "text": "Name is Sam.", "learned": 100, "used": 200, "uses": 7},
        {"id": 8, "text": "Likes jazz.", "learned": 150}
    ]}"#;
    const CONVERSATION: &str = r#"{"digest": [{"text": "asked \"ask 0\"", "at": 5}],
        "turns": [{"asked": "Open Notepad", "replied": "Done.", "at": 10}]}"#;

    fn files(folder: &Folder) -> EarlierFiles {
        EarlierFiles {
            notes: Some(folder.file("memory.json")),
            conversation: Some(folder.file("conversation.json")),
            backup: Some(folder.file("backup")),
        }
    }

    fn open(folder: &Folder) -> Archive {
        Archive::open(&folder.file("dendri.db"), &files(folder)).expect("the archive opens")
    }

    #[test]
    fn everything_moves_over_once_and_the_files_become_a_backup() {
        let folder = Folder::new("earlier");
        std::fs::write(folder.file("memory.json"), NOTES).expect("written");
        std::fs::write(folder.file("conversation.json"), CONVERSATION).expect("written");
        let archive = open(&folder);
        let memory = Memory::new(archive.clone());
        assert!(!memory.enabled(), "learning stays off");
        let notes = memory.newest("", 10);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].text, "Likes jazz.");
        assert_eq!((notes[1].uses, notes[1].used), (7, 200));
        assert_eq!(History::new(archive).exchanges(), 2);
        assert!(!folder.file("memory.json").exists());
        assert!(folder.file("backup").join("memory.json").exists());
        assert!(folder.file("backup").join("conversation.json").exists());

        let again = Memory::new(open(&folder));
        assert_eq!(again.newest("", 10).len(), 2);
    }

    /// The file is still in its old place, as after a crash between the copy and the move.
    #[test]
    fn a_file_that_stayed_behind_does_not_bring_deleted_notes_back() {
        let folder = Folder::new("earlier-stayed");
        let old = folder.file("memory.json");
        std::fs::write(&old, NOTES).expect("written");
        let written = std::fs::metadata(&old)
            .and_then(|about| about.modified())
            .expect("a time");
        drop(open(&folder));
        std::fs::rename(folder.file("backup").join("memory.json"), &old).expect("moved back");
        std::fs::File::options()
            .append(true)
            .open(&old)
            .and_then(|file| file.set_modified(written))
            .expect("as it was");
        let archive = Archive::open(&folder.file("dendri.db"), &EarlierFiles::none())
            .expect("the archive opens");
        let memory = Memory::new(archive);
        for note in memory.newest("", 10) {
            memory.forget(note.id).expect("forgotten");
        }
        drop(memory);
        assert!(Memory::new(open(&folder)).newest("", 10).is_empty());
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_the_other_still_moves() {
        let folder = Folder::new("earlier-damaged");
        std::fs::write(folder.file("memory.json"), "{ not json").expect("written");
        std::fs::write(folder.file("conversation.json"), CONVERSATION).expect("written");
        let archive = open(&folder);
        assert!(Memory::new(archive.clone()).newest("", 10).is_empty());
        assert_eq!(History::new(archive).exchanges(), 2);
        assert!(folder.file("memory.unreadable.json").exists());
    }

    #[test]
    fn deleting_deletes_the_backup_too() {
        let folder = Folder::new("earlier-deleted");
        std::fs::write(folder.file("memory.json"), NOTES).expect("written");
        std::fs::write(folder.file("conversation.json"), CONVERSATION).expect("written");
        let archive = open(&folder);
        Memory::new(archive.clone())
            .forget_all()
            .expect("forgotten");
        assert!(!folder.holds("Likes jazz"));
        assert!(folder.holds("Open Notepad"));
        History::new(archive).clear().expect("cleared");
        assert!(!folder.holds("Open Notepad"));
    }

    #[test]
    fn a_backup_is_dropped_after_a_month() {
        let folder = Folder::new("earlier-old");
        std::fs::write(folder.file("memory.json"), NOTES).expect("written");
        drop(open(&folder));
        let backup = folder.file("backup").join("memory.json");
        drop(open(&folder));
        assert!(backup.exists());
        std::fs::File::options()
            .append(true)
            .open(&backup)
            .and_then(|file| file.set_modified(SystemTime::now() - BACKUP_FOR * 2))
            .expect("made older");
        drop(open(&folder));
        assert!(!backup.exists());
    }
}
