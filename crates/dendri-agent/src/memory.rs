/*!
    What Dendri learns about the user over time, kept on this computer only.

    The model saves short notes with the `remember` tool: one sentence each about
    a lasting preference or fact, such as "Prefers dark mode." Nothing else is
    stored: no conversation text, no screenshots, and every note is checked for
    anything that looks like a password, key, code or card number before it is
    kept. Before each request, the notes that share words with it (and, when
    there are few of those, the most used ones) go into the system prompt, up to
    a fixed size. The user sees, edits and deletes every note in Settings, and
    can switch the whole thing off.

    `Memory` is a cheap handle; every clone shares the same notes and file.
*/

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Longest note kept, in characters. Longer text is a transcript, not a note.
pub const MAX_NOTE_CHARS: usize = 240;
/// Most notes kept; past this the least used one makes room.
const MAX_NOTES: usize = 300;
/// Most characters of notes put into one request's system prompt.
const PROMPT_BUDGET: usize = 1_500;
/// Notes always offered when few share words with the request, such as the user's name.
const GENERAL_NOTES: usize = 3;
/// Words shorter than this carry no meaning for matching.
const MIN_WORD: usize = 3;
/// A run of this many digits looks like a card, account or phone number.
const LONG_NUMBER: usize = 12;
/// A word this long that mixes letters and digits looks like a key or token.
const KEY_LIKE: usize = 20;

/// Words that mean a note holds, or is about, a secret.
const SECRET_WORDS: &[&str] = &[
    "password",
    "passwd",
    "passcode",
    "passphrase",
    "api key",
    "api_key",
    "apikey",
    "secret",
    "token",
    "private key",
    "seed phrase",
    "recovery phrase",
    "recovery code",
    "pin code",
    "pin is",
    "cvv",
    "cvc",
    "security code",
    "social security",
    "otp",
];
/// How common keys and tokens start.
const SECRET_PREFIXES: &[&str] = &[
    "sk-",
    "sk_",
    "ghp_",
    "gho_",
    "github_pat_",
    "xox",
    "akia",
    "aiza",
    "-----begin",
];
/// Common words that say nothing about what a request is about.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "you", "your", "are", "was", "were",
    "have", "has", "had", "can", "could", "would", "should", "will", "please", "into", "onto",
    "about", "what", "when", "where", "which", "who", "how", "then", "than", "them", "they",
    "user", "users", "prefers", "likes", "wants", "uses", "open", "make", "some", "all",
];

/// One thing Dendri remembers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
    /// When it was saved, in seconds since 1970.
    pub learned: u64,
    /// When it last went into a request, in seconds since 1970; 0 for never.
    #[serde(default)]
    pub used: u64,
    #[serde(default)]
    pub uses: u32,
}

/// What became of a note handed to `remember`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remembered {
    Saved(Note),
    /// A note with the same words was already there.
    AlreadyKnown,
    /// The user switched memory off.
    Off,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MemoryError {
    #[error("a note cannot be empty")]
    Empty,
    #[error("keep a note to one short sentence, under {MAX_NOTE_CHARS} characters")]
    TooLong,
    #[error("that looks like a password, key, code or account number, which Dendri never keeps")]
    Secret,
    #[error("there is no note {0}")]
    Missing(u64),
    #[error("could not save memory: {0}")]
    Save(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MemoryFile {
    #[serde(default = "on")]
    enabled: bool,
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    notes: Vec<Note>,
}

fn on() -> bool {
    true
}

impl Default for MemoryFile {
    fn default() -> Self {
        Self {
            enabled: true,
            next_id: 1,
            notes: Vec::new(),
        }
    }
}

struct State {
    path: PathBuf,
    file: MemoryFile,
}

/// Dendri's notes about the user. Clones share one store.
#[derive(Clone)]
pub struct Memory(Arc<Mutex<State>>);

impl Memory {
    /**
        Opens the notes at `path`. A missing file starts empty. A file that does not
        parse is moved aside, so the next save cannot overwrite what is in it.
    */
    pub fn open(path: &Path) -> Self {
        let file = match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<MemoryFile>(&text) {
                Ok(file) => file,
                Err(error) => {
                    let aside = path.with_extension("unreadable.json");
                    tracing::warn!(%error, aside = %aside.display(), "memory file is damaged; starting fresh");
                    if let Err(error) = std::fs::rename(path, &aside) {
                        tracing::warn!(%error, "could not move the damaged memory file aside");
                    }
                    MemoryFile::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => MemoryFile::default(),
            Err(error) => {
                tracing::warn!(%error, "could not read memory; starting empty");
                MemoryFile::default()
            }
        };
        Self(Arc::new(Mutex::new(State {
            path: path.to_owned(),
            file,
        })))
    }

    /// Notes that live only in this process, for tests.
    pub fn in_memory() -> Self {
        Self(Arc::new(Mutex::new(State {
            path: PathBuf::new(),
            file: MemoryFile::default(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn enabled(&self) -> bool {
        self.state().file.enabled
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), MemoryError> {
        let mut state = self.state();
        state.file.enabled = enabled;
        state.save()
    }

    /// Every note, newest first.
    pub fn notes(&self) -> Vec<Note> {
        let mut notes = self.state().file.notes.clone();
        notes.sort_by(|a, b| b.learned.cmp(&a.learned).then(b.id.cmp(&a.id)));
        notes
    }

    /// Keeps a new note, unless memory is off or the same note is already there.
    pub fn remember(&self, text: &str) -> Result<Remembered, MemoryError> {
        let text = clean(text)?;
        let mut state = self.state();
        if !state.file.enabled {
            return Ok(Remembered::Off);
        }
        let key = text.to_lowercase();
        if state
            .file
            .notes
            .iter()
            .any(|note| note.text.to_lowercase() == key)
        {
            return Ok(Remembered::AlreadyKnown);
        }
        let id = state.file.next_id.max(1);
        state.file.next_id = id + 1;
        let note = Note {
            id,
            text,
            learned: now(),
            used: 0,
            uses: 0,
        };
        state.file.notes.push(note.clone());
        state.make_room();
        state.save()?;
        tracing::info!(id, "kept a new memory note");
        Ok(Remembered::Saved(note))
    }

    /// Replaces a note's words, with the same checks as a new note.
    pub fn edit(&self, id: u64, text: &str) -> Result<(), MemoryError> {
        let text = clean(text)?;
        let mut state = self.state();
        let note = state
            .file
            .notes
            .iter_mut()
            .find(|note| note.id == id)
            .ok_or(MemoryError::Missing(id))?;
        note.text = text;
        state.save()
    }

    pub fn forget(&self, id: u64) -> Result<(), MemoryError> {
        let mut state = self.state();
        let before = state.file.notes.len();
        state.file.notes.retain(|note| note.id != id);
        if state.file.notes.len() == before {
            return Err(MemoryError::Missing(id));
        }
        state.save()
    }

    pub fn forget_all(&self) -> Result<(), MemoryError> {
        let mut state = self.state();
        state.file.notes.clear();
        state.save()
    }

    /**
        The notes worth showing the model for this request, as a block for the
        system prompt, and marks them used. Empty when memory is off or empty.
    */
    pub fn context_for(&self, request: &str) -> String {
        let mut state = self.state();
        if !state.file.enabled || state.file.notes.is_empty() {
            return String::new();
        }
        let chosen = choose(&state.file.notes, request, PROMPT_BUDGET);
        if chosen.is_empty() {
            return String::new();
        }
        let stamp = now();
        let mut lines = Vec::with_capacity(chosen.len());
        for id in chosen {
            if let Some(note) = state.file.notes.iter_mut().find(|note| note.id == id) {
                note.used = stamp;
                note.uses = note.uses.saturating_add(1);
                lines.push(format!("- {}", note.text));
            }
        }
        if let Err(error) = state.save() {
            tracing::warn!(%error, "could not record which notes were used");
        }
        lines.join("\n")
    }
}

impl State {
    fn save(&self) -> Result<(), MemoryError> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&self.file)
            .map_err(|error| MemoryError::Save(error.to_string()))?;
        let temporary = self.path.with_extension("tmp");
        std::fs::write(&temporary, text)
            .and_then(|()| std::fs::rename(&temporary, &self.path))
            .map_err(|error| {
                // The rename failed, so the temporary copy is only clutter.
                let _ = std::fs::remove_file(&temporary);
                MemoryError::Save(error.to_string())
            })
    }

    /// Drops the least used, oldest notes past the limit.
    fn make_room(&mut self) {
        while self.file.notes.len() > MAX_NOTES {
            let weakest = self
                .file
                .notes
                .iter()
                .enumerate()
                .min_by_key(|(_, note)| (note.uses, note.used.max(note.learned)))
                .map(|(index, _)| index);
            match weakest {
                Some(index) => {
                    self.file.notes.remove(index);
                }
                None => break,
            }
        }
    }
}

/// Trims a note to one line and refuses anything empty, long or secret.
pub fn clean(text: &str) -> Result<String, MemoryError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(MemoryError::Empty);
    }
    if text.chars().count() > MAX_NOTE_CHARS {
        return Err(MemoryError::TooLong);
    }
    if looks_secret(&text) {
        return Err(MemoryError::Secret);
    }
    Ok(text)
}

/// True for text that names or holds a password, key, code or long number.
pub fn looks_secret(text: &str) -> bool {
    let lower = text.to_lowercase();
    if SECRET_WORDS
        .iter()
        .any(|word| contains_phrase(&lower, word))
    {
        return true;
    }
    let mut digits = 0;
    for character in lower.chars() {
        if character.is_ascii_digit() {
            digits += 1;
            if digits >= LONG_NUMBER {
                return true;
            }
        } else if !matches!(character, ' ' | '-' | '.') {
            digits = 0;
        }
    }
    lower.split_whitespace().any(|word| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_');
        SECRET_PREFIXES
            .iter()
            .any(|prefix| word.starts_with(prefix))
            || (word.chars().count() >= KEY_LIKE
                && word.chars().any(|c| c.is_ascii_digit())
                && word.chars().any(|c| c.is_ascii_alphabetic())
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '=' | '+' | '/')))
    })
}

/// True when `phrase` appears in `text` with no letter right before or after it.
fn contains_phrase(text: &str, phrase: &str) -> bool {
    text.match_indices(phrase).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + phrase.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// Meaningful words of a text, lowercased, with a plural `s` dropped.
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_WORD)
        .map(|word| {
            let lower = word.to_lowercase();
            match lower.strip_suffix('s') {
                Some(stem) if stem.chars().count() >= MIN_WORD => stem.to_owned(),
                _ => lower,
            }
        })
        .filter(|word| !STOP_WORDS.contains(&word.as_str()))
        .collect()
}

/// Ids of the notes for a request: those sharing the most words first, then the most used, within `budget` characters.
fn choose(notes: &[Note], request: &str, budget: usize) -> Vec<u64> {
    let wanted = words(request);
    let mut ranked: Vec<(usize, &Note)> = notes
        .iter()
        .map(|note| (words(&note.text).intersection(&wanted).count(), note))
        .collect();
    ranked.sort_by(|(score_a, a), (score_b, b)| {
        score_b
            .cmp(score_a)
            .then(b.uses.cmp(&a.uses))
            .then(b.learned.cmp(&a.learned))
    });
    let matching = ranked.iter().filter(|(score, _)| *score > 0).count();
    let wanted_count = matching.max(GENERAL_NOTES);
    let mut chosen = Vec::new();
    let mut used = 0;
    for (_, note) in ranked.into_iter().take(wanted_count) {
        let cost = note.text.len() + 3;
        if used + cost > budget {
            continue;
        }
        used += cost;
        chosen.push(note.id);
    }
    chosen
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_kept_once_and_can_be_edited_and_forgotten() {
        let memory = Memory::in_memory();
        let Ok(Remembered::Saved(note)) = memory.remember("  Prefers   dark mode. ") else {
            panic!("the note should be saved");
        };
        assert_eq!(note.text, "Prefers dark mode.");
        assert_eq!(
            memory.remember("prefers dark mode."),
            Ok(Remembered::AlreadyKnown)
        );
        memory.edit(note.id, "Prefers light mode.").unwrap();
        assert_eq!(memory.notes()[0].text, "Prefers light mode.");
        memory.forget(note.id).unwrap();
        assert!(memory.notes().is_empty());
        assert_eq!(memory.forget(note.id), Err(MemoryError::Missing(note.id)));
    }

    #[test]
    fn secrets_and_transcripts_are_refused() {
        let memory = Memory::in_memory();
        for secret in [
            "Their password is hunter2",
            "API key: sk-abc123",
            "Card 4111 1111 1111 1111",
            "Uses token ghp_16C7e42F292c6912E7710c838347Ae178B4a",
            "Repo key a1b2c3d4e5f6a7b8c9d0e1f2",
        ] {
            assert_eq!(
                memory.remember(secret),
                Err(MemoryError::Secret),
                "{secret}"
            );
        }
        let transcript = "word ".repeat(MAX_NOTE_CHARS);
        assert_eq!(memory.remember(&transcript), Err(MemoryError::TooLong));
        assert_eq!(memory.remember("   "), Err(MemoryError::Empty));
        assert!(memory.remember("Works on tokenizers for Rust").is_ok());
        assert!(memory.remember("Calls Mom on Sundays at 5").is_ok());
    }

    #[test]
    fn nothing_is_kept_or_offered_while_memory_is_off() {
        let memory = Memory::in_memory();
        memory.remember("Name is Sam.").unwrap();
        memory.set_enabled(false).unwrap();
        assert_eq!(memory.remember("Likes jazz."), Ok(Remembered::Off));
        assert_eq!(memory.context_for("play some music"), "");
    }

    #[test]
    fn matching_notes_come_first_and_general_ones_fill_in() {
        let memory = Memory::in_memory();
        memory.remember("Name is Sam.").unwrap();
        memory
            .remember("Plays music in Spotify, not YouTube.")
            .unwrap();
        memory
            .remember("Saves screenshots to the Pictures folder.")
            .unwrap();
        memory.remember("Writes code in VS Code.").unwrap();
        let context = memory.context_for("play my music");
        assert!(context.starts_with("- Plays music in Spotify"), "{context}");
        assert_eq!(context.lines().count(), GENERAL_NOTES);
        let used: u32 = memory.notes().iter().map(|note| note.uses).sum();
        assert_eq!(used, GENERAL_NOTES as u32);
    }

    #[test]
    fn the_prompt_block_stays_within_its_budget() {
        let mut notes = Vec::new();
        for id in 0..50 {
            notes.push(Note {
                id,
                text: format!("Music note {id} {}", "x".repeat(100)),
                learned: id,
                used: 0,
                uses: 0,
            });
        }
        let chosen = choose(&notes, "music", 500);
        let size: usize = notes
            .iter()
            .filter(|note| chosen.contains(&note.id))
            .map(|note| note.text.len() + 3)
            .sum();
        assert!(size <= 500 && !chosen.is_empty());
    }

    #[test]
    fn notes_survive_a_restart_and_a_damaged_file_is_set_aside() {
        let folder = std::env::temp_dir().join(format!("dendri-memory-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("memory.json");
        Memory::open(&path).remember("Name is Sam.").unwrap();
        assert_eq!(Memory::open(&path).notes()[0].text, "Name is Sam.");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(Memory::open(&path).notes().is_empty());
        assert!(path.with_extension("unreadable.json").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_oldest_least_used_note_makes_room() {
        let memory = Memory::in_memory();
        for index in 0..=MAX_NOTES {
            memory.remember(&format!("Fact number {index}")).unwrap();
        }
        assert_eq!(memory.notes().len(), MAX_NOTES);
    }
}
