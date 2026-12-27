/*!
    Where the notes, the conversation and the history are kept. When the file
    cannot be opened, Dendri still works and says plainly that nothing lasts.
*/

use dendri_agent::archive::{Archive, ArchiveError, EarlierFiles};
use dendri_core::AppPaths;

/// Everything Dendri keeps for good, and why it could not be opened, when it could not.
pub struct SavedData {
    pub archive: Archive,
    pub problem: Option<String>,
}

impl SavedData {
    /// Opens the file, taking over what earlier versions kept in files of their own.
    pub fn open(paths: &AppPaths) -> Result<Self, ArchiveError> {
        let earlier = EarlierFiles {
            notes: Some(paths.earlier_memory_file()),
            conversation: Some(paths.earlier_conversation_file()),
            backup: Some(paths.backup_dir()),
        };
        match Archive::open(&paths.archive_file(), &earlier) {
            Ok(archive) => Ok(Self {
                archive,
                problem: None,
            }),
            Err(error) => {
                tracing::error!(%error, "the saved data could not be opened, so nothing lasts this time");
                Self::only_now(error.to_string())
            }
        }
    }

    /// Keeps everything only until Dendri closes, because of `problem`.
    fn only_now(problem: String) -> Result<Self, ArchiveError> {
        Ok(Self {
            archive: Archive::in_memory()?,
            problem: Some(problem),
        })
    }

    #[cfg(test)]
    pub fn for_tests() -> Self {
        Self {
            archive: Archive::in_memory().expect("an archive"),
            problem: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_cannot_be_opened_does_not_stop_dendri() {
        let folder = std::env::temp_dir().join(format!("dendri-saved-data-{}", std::process::id()));
        // A folder stands where the file should be.
        std::fs::create_dir_all(folder.join("dendri.db")).expect("the folder is made");
        let saved = SavedData::open(&AppPaths::at(&folder, &folder)).expect("Dendri starts");
        assert!(saved.problem.is_some());
        let memory = dendri_agent::Memory::new(saved.archive);
        memory
            .remember("Likes jazz.")
            .expect("kept until it closes");
        assert_eq!(memory.count(), 1);
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }
}
