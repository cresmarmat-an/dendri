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

    `Memory` is a cheap handle; every clone shares the same archive.
*/

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Deserialize;

use crate::archive::{self, Archive, ArchiveError};

/// Longest note kept, in characters. Longer text is a transcript, not a note.
pub const MAX_NOTE_CHARS: usize = 240;
/// Notes that share words with a request, looked at more closely to pick the ones to send.
const CANDIDATES: usize = 60;
/// Under what name the archive keeps whether learning is on.
const ENABLED: &str = "memory.enabled";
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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Note {
    pub id: i64,
    pub text: String,
    /// When it was saved, in seconds since 1970.
    pub learned: i64,
    /// When it last went into a request, in seconds since 1970; 0 for never.
    #[serde(default)]
    pub used: i64,
    #[serde(default)]
    pub uses: i64,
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
    Missing(i64),
    #[error("could not save memory: {0}")]
    Save(#[from] ArchiveError),
}

/// The notes as Dendri 0.1.1 and earlier kept them in `memory.json`.
#[derive(Deserialize)]
struct EarlierNotes {
    #[serde(default = "on")]
    enabled: bool,
    #[serde(default)]
    notes: Vec<Note>,
}

fn on() -> bool {
    true
}

/// Copies the notes of an earlier version into the archive; false when they cannot be read.
pub(crate) fn take_in(connection: &Connection, text: &str) -> Result<bool, ArchiveError> {
    let Ok(earlier) = serde_json::from_str::<EarlierNotes>(text) else {
        return Ok(false);
    };
    archive::set_setting(connection, ENABLED, switch(earlier.enabled))?;
    for note in &earlier.notes {
        if !known(connection, &note.text)? {
            insert(connection, note)?;
        }
    }
    Ok(true)
}

fn switch(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

fn is_enabled(connection: &Connection) -> Result<bool, ArchiveError> {
    let kept = archive::setting(connection, ENABLED)?;
    Ok(kept.as_deref() != Some(switch(false)))
}

/// Whether there is a note with these words already.
fn known(connection: &Connection, text: &str) -> Result<bool, ArchiveError> {
    Ok(connection
        .prepare_cached("SELECT 1 FROM notes WHERE same = ?1")?
        .exists([text.to_lowercase()])?)
}

/// Adds `note` under the next id, not its own, and returns that id.
fn insert(connection: &Connection, note: &Note) -> Result<i64, ArchiveError> {
    connection
        .prepare_cached(
            "INSERT INTO notes (text, same, learned, used, uses) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            note.text,
            note.text.to_lowercase(),
            note.learned,
            note.used,
            note.uses
        ])?;
    Ok(connection.last_insert_rowid())
}

fn note(row: &Row<'_>) -> Result<Note, rusqlite::Error> {
    Ok(Note {
        id: row.get(0)?,
        text: row.get(1)?,
        learned: row.get(2)?,
        used: row.get(3)?,
        uses: row.get(4)?,
    })
}

const COLUMNS: &str = "notes.id, notes.text, notes.learned, notes.used, notes.uses";

fn listed(
    connection: &Connection,
    query: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<Note>, ArchiveError> {
    let mut statement = connection.prepare_cached(query)?;
    let rows = statement.query_map(values, note)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Notes that share words with `request`, the best matches first.
fn matching(
    connection: &Connection,
    request: &str,
    most: usize,
) -> Result<Vec<Note>, ArchiveError> {
    let words = words(request);
    let Some(wanted) = archive::any_of(words.iter().map(String::as_str)) else {
        return Ok(Vec::new());
    };
    listed(
        connection,
        &format!(
            "SELECT {COLUMNS} FROM notes_words JOIN notes ON notes.id = notes_words.rowid
             WHERE notes_words MATCH ?1 ORDER BY notes_words.rank LIMIT ?2"
        ),
        params![wanted, most as i64],
    )
}

/// Dendri's notes about the user. Clones share one archive.
#[derive(Clone)]
pub struct Memory(Archive);

impl Memory {
    pub fn new(archive: Archive) -> Self {
        Self(archive)
    }

    pub fn enabled(&self) -> bool {
        self.0.read(is_enabled).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read whether learning is on, so it counts as off");
            false
        })
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), MemoryError> {
        self.0
            .change(|connection| archive::set_setting(connection, ENABLED, switch(enabled)))?;
        Ok(())
    }

    /// The newest `most` notes that hold every word of `words`, newest first.
    pub fn newest(&self, words: &str, most: usize) -> Vec<Note> {
        let most = most as i64;
        self.0
            .read(|connection| match archive::all_of(words) {
                Some(words) => listed(
                    connection,
                    &format!(
                        "SELECT {COLUMNS} FROM notes_words JOIN notes ON notes.id = notes_words.rowid
                         WHERE notes_words MATCH ?1 ORDER BY notes.id DESC LIMIT ?2"
                    ),
                    params![words, most],
                ),
                None => listed(
                    connection,
                    &format!("SELECT {COLUMNS} FROM notes ORDER BY notes.id DESC LIMIT ?1"),
                    params![most],
                ),
            })
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not list the notes");
                Vec::new()
            })
    }

    /// The notes that fit `request` best, at most `most`, for looking something up.
    pub fn closest(&self, request: &str, most: usize) -> Result<Vec<Note>, ArchiveError> {
        self.0
            .read(|connection| matching(connection, request, most))
    }

    /// How many notes there are.
    pub fn count(&self) -> usize {
        let count = self.0.read(|connection| {
            let count: i64 = connection
                .prepare_cached("SELECT count(*) FROM notes")?
                .query_row([], |row| row.get(0))?;
            Ok(usize::try_from(count).unwrap_or_default())
        });
        count.unwrap_or_else(|error| {
            tracing::warn!(%error, "could not count the notes");
            0
        })
    }

    /// Keeps a new note, unless memory is off or the same note is already there.
    pub fn remember(&self, text: &str) -> Result<Remembered, MemoryError> {
        let text = clean(text)?;
        let remembered = self.0.change(|connection| {
            if !is_enabled(connection)? {
                return Ok(Remembered::Off);
            }
            if known(connection, &text)? {
                return Ok(Remembered::AlreadyKnown);
            }
            let mut note = Note {
                id: 0,
                text,
                learned: now(),
                used: 0,
                uses: 0,
            };
            note.id = insert(connection, &note)?;
            Ok(Remembered::Saved(note))
        })?;
        if let Remembered::Saved(note) = &remembered {
            tracing::info!(id = note.id, "kept a new memory note");
        }
        Ok(remembered)
    }

    /// Replaces a note's words, with the same checks as a new note.
    pub fn edit(&self, id: i64, text: &str) -> Result<(), MemoryError> {
        let text = clean(text)?;
        let changed = self.0.delete(|connection| {
            Ok(connection.execute(
                "UPDATE notes SET text = ?1, same = ?2 WHERE id = ?3",
                params![text, text.to_lowercase(), id],
            )?)
        })?;
        self.found(id, changed)
    }

    pub fn forget(&self, id: i64) -> Result<(), MemoryError> {
        let deleted = self.0.delete(|connection| {
            Ok(connection.execute("DELETE FROM notes WHERE id = ?1", [id])?)
        })?;
        self.found(id, deleted)
    }

    /// The words that were there are gone, so an earlier version's copy of them goes too.
    fn found(&self, id: i64, rows: usize) -> Result<(), MemoryError> {
        self.0.earlier().forget_notes();
        if rows == 0 {
            return Err(MemoryError::Missing(id));
        }
        Ok(())
    }

    pub fn forget_all(&self) -> Result<(), MemoryError> {
        self.0
            .delete(|connection| Ok(connection.execute("DELETE FROM notes", [])?))?;
        self.0.earlier().forget_notes();
        Ok(())
    }

    /**
        The notes worth showing the model for this request, as a block for the
        system prompt, and marks them used. Empty when memory is off or empty.
    */
    pub fn context_for(&self, request: &str) -> String {
        let lines = self.0.change(|connection| {
            if !is_enabled(connection)? {
                return Ok(Vec::new());
            }
            let mut notes = matching(connection, request, CANDIDATES)?;
            let general = listed(
                connection,
                &format!("SELECT {COLUMNS} FROM notes ORDER BY uses DESC, learned DESC LIMIT ?1"),
                params![GENERAL_NOTES as i64],
            )?;
            for note in general {
                if !notes.iter().any(|other| other.id == note.id) {
                    notes.push(note);
                }
            }
            let stamp = now();
            let mut lines = Vec::new();
            for id in choose(&notes, request, PROMPT_BUDGET) {
                let text: Option<String> = connection
                    .prepare_cached(
                        "UPDATE notes SET used = ?1, uses = uses + 1 WHERE id = ?2 RETURNING text",
                    )?
                    .query_row(params![stamp, id], |row| row.get(0))
                    .optional()?;
                lines.extend(text.map(|text| format!("- {text}")));
            }
            Ok(lines)
        });
        match lines {
            Ok(lines) => lines.join("\n"),
            Err(error) => {
                tracing::warn!(%error, "the request goes without notes");
                String::new()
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
pub(crate) fn words(text: &str) -> BTreeSet<String> {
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
fn choose(notes: &[Note], request: &str, budget: usize) -> Vec<i64> {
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

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::test_support::Folder;
    use crate::archive::EarlierFiles;

    fn memory() -> Memory {
        Memory::new(Archive::in_memory().expect("an archive"))
    }

    #[test]
    fn notes_are_kept_once_and_can_be_edited_and_forgotten() {
        let memory = memory();
        let Ok(Remembered::Saved(note)) = memory.remember("  Prefers   dark mode. ") else {
            panic!("the note should be saved");
        };
        assert_eq!(note.text, "Prefers dark mode.");
        assert_eq!(
            memory.remember("prefers dark mode."),
            Ok(Remembered::AlreadyKnown)
        );
        memory.edit(note.id, "Prefers light mode.").unwrap();
        assert_eq!(memory.newest("", 1)[0].text, "Prefers light mode.");
        memory.forget(note.id).unwrap();
        assert!(memory.newest("", 1).is_empty());
        assert_eq!(memory.forget(note.id), Err(MemoryError::Missing(note.id)));
    }

    #[test]
    fn secrets_and_transcripts_are_refused() {
        let memory = memory();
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
        let memory = memory();
        memory.remember("Name is Sam.").unwrap();
        memory.set_enabled(false).unwrap();
        assert_eq!(memory.remember("Likes jazz."), Ok(Remembered::Off));
        assert_eq!(memory.context_for("play some music"), "");
    }

    #[test]
    fn matching_notes_come_first_and_general_ones_fill_in() {
        let memory = memory();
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
        let used: i64 = memory.newest("", 9).iter().map(|note| note.uses).sum();
        assert_eq!(used, GENERAL_NOTES as i64);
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
    fn notes_are_found_by_their_words() {
        let memory = memory();
        for note in ["Keeps invoices in Documents.", "Likes jazz.", "Mom is Ana."] {
            memory.remember(note).unwrap();
        }
        let found = |words: &str| memory.newest(words, 9).len();
        assert_eq!(found("invoice"), 1);
        assert_eq!(found("documents inv"), 1);
        assert_eq!(found("jazz documents"), 0);
        assert_eq!(found(""), 3);
        assert_eq!(memory.count(), 3);
        let closest = memory.closest("where are my invoices", 2).unwrap();
        assert_eq!(closest.len(), 1);
        memory
            .edit(closest[0].id, "Keeps receipts in Downloads.")
            .unwrap();
        assert_eq!((found("invoice"), found("receipts")), (0, 1));
    }

    /// Nothing makes room for anything any more: a note goes only when the user deletes it.
    #[test]
    fn notes_are_kept_however_many_there_are() {
        let memory = memory();
        for index in 0..400 {
            memory.remember(&format!("Fact number {index}")).unwrap();
        }
        assert_eq!(memory.count(), 400);
        assert!(memory.context_for("fact 7").len() <= PROMPT_BUDGET);
    }

    #[test]
    fn a_forgotten_note_is_gone_from_the_file_too() {
        let folder = Folder::new("memory-forgotten");
        let archive = Archive::open(&folder.file("dendri.db"), &EarlierFiles::none()).unwrap();
        let memory = Memory::new(archive);
        let Ok(Remembered::Saved(note)) = memory.remember("Lives in Zanzibar.") else {
            panic!("the note should be saved");
        };
        memory.edit(note.id, "Lives in Yokohama.").unwrap();
        assert!(!folder.holds("Zanzibar") && !folder.holds("zanzibar"));
        memory.forget(note.id).unwrap();
        assert!(!folder.holds("Yokohama") && !folder.holds("yokohama"));
        memory.remember("Lives in Xanadu.").unwrap();
        memory.forget_all().unwrap();
        assert!(!folder.holds("Xanadu") && !folder.holds("xanadu"));
        assert_eq!(memory.count(), 0);
    }
}
