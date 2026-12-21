/*!
    One running conversation per installation, so "now save it" knows what
    "it" is today, tomorrow and after a restart. Every provider is called fresh
    for each request, so this is what makes talking back and forth work.

    The newest exchanges go with each request whole. Older ones are folded
    into a short digest, one clipped line each with how long ago it was, and
    the oldest digest lines are dropped, so requests stay fast and inside every
    program's context window however long the conversation runs. The digest
    is labelled as old and possibly out of date, and the new request always
    comes last and wins, so a week-old remark cannot steer a fresh command.

    The conversation is kept in one file on this computer and goes nowhere
    but to the program answering the request. Starting fresh deletes it.
    Facts worth keeping for good belong in `memory`, not here.
*/

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Most exchanges sent whole with each request.
const WHOLE_TURNS: usize = 6;
/// Most characters of whole exchanges sent with a request; the newest one always goes whole.
const WHOLE_CHARS: usize = 24_000;
/// Most older exchanges kept in the digest.
const DIGEST_LINES: usize = 30;
/// Characters of a request or answer kept in its digest line.
const DIGEST_CLIP: usize = 140;
/// Recent exchanges older than this say how long ago they were, in seconds.
const SAY_AGE_AFTER: u64 = 30 * 60;

/// One request and what Dendri said back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Turn {
    asked: String,
    replied: String,
    /// Seconds since the Unix epoch.
    at: u64,
}

/// An older exchange folded into one short line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DigestLine {
    text: String,
    at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HistoryFile {
    digest: Vec<DigestLine>,
    turns: Vec<Turn>,
}

struct State {
    /// Empty for a conversation that is never saved, as in tests.
    path: PathBuf,
    file: HistoryFile,
}

/// The conversation so far. Clones share one store.
#[derive(Clone)]
pub struct History(Arc<Mutex<State>>);

impl History {
    /**
        Opens the conversation saved at `path`. A missing file starts empty. A
        file that does not parse is moved aside, so the next save cannot
        overwrite what is in it.
    */
    pub fn open(path: &Path) -> Self {
        let file = match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<HistoryFile>(&text) {
                Ok(file) => file,
                Err(error) => {
                    let aside = path.with_extension("unreadable.json");
                    tracing::warn!(%error, aside = %aside.display(), "conversation file is damaged; starting fresh");
                    if let Err(error) = std::fs::rename(path, &aside) {
                        tracing::warn!(%error, "could not move the damaged conversation file aside");
                    }
                    HistoryFile::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => HistoryFile::default(),
            Err(error) => {
                tracing::warn!(%error, "could not read the conversation; starting empty");
                HistoryFile::default()
            }
        };
        Self(Arc::new(Mutex::new(State {
            path: path.to_owned(),
            file,
        })))
    }

    /// A conversation that lives only in this process, for tests.
    pub fn in_memory() -> Self {
        Self(Arc::new(Mutex::new(State {
            path: PathBuf::new(),
            file: HistoryFile::default(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keeps a finished exchange, folds older ones into the digest and saves.
    pub fn remember(&self, asked: &str, replied: &str, now: SystemTime) {
        let asked = asked.trim();
        if asked.is_empty() {
            return;
        }
        let mut state = self.state();
        state.file.turns.push(Turn {
            asked: asked.to_owned(),
            replied: replied.trim().to_owned(),
            at: seconds(now),
        });
        compact(&mut state.file);
        state.save();
    }

    /// Forgets the whole conversation and deletes its file.
    pub fn clear(&self) {
        let mut state = self.state();
        state.file = HistoryFile::default();
        if state.path.as_os_str().is_empty() {
            return;
        }
        match std::fs::remove_file(&state.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "could not delete the conversation file; emptying it");
                state.save();
            }
        }
    }

    /// How many exchanges the conversation holds, whole or folded.
    pub fn exchanges(&self) -> usize {
        let state = self.state();
        state.file.turns.len() + state.file.digest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exchanges() == 0
    }

    /// `prompt` with the conversation so far in front of it, or unchanged when there is none.
    pub fn with_context(&self, prompt: &str, now: SystemTime) -> String {
        let state = self.state();
        let file = &state.file;
        if file.turns.is_empty() && file.digest.is_empty() {
            return prompt.to_owned();
        }
        let now = seconds(now);
        let mut text = String::from(
            "Earlier in this conversation (for context only; act on the new request, which comes last and wins):\n",
        );
        if !file.digest.is_empty() {
            text.push_str("Older, in brief, and possibly out of date:\n");
            for line in &file.digest {
                text.push_str(&format!("- {}: {}\n", ago(now, line.at), line.text));
            }
            text.push_str("Recent:\n");
        }
        for turn in &file.turns {
            let age = now.saturating_sub(turn.at);
            if age > SAY_AGE_AFTER {
                text.push_str(&format!("({})\n", ago(now, turn.at)));
            }
            text.push_str("User: ");
            text.push_str(&turn.asked);
            text.push('\n');
            if !turn.replied.is_empty() {
                text.push_str("You: ");
                text.push_str(&turn.replied);
                text.push('\n');
            }
        }
        text.push_str("\nNew request:\n");
        text.push_str(prompt);
        text
    }
}

impl State {
    /// Writes the conversation through a temporary file, so a crash mid-save leaves the old one.
    fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let text = match serde_json::to_string_pretty(&self.file) {
            Ok(text) => text,
            Err(error) => {
                tracing::warn!(%error, "could not save the conversation");
                return;
            }
        };
        let temporary = self.path.with_extension("tmp");
        let saved =
            std::fs::write(&temporary, text).and_then(|()| std::fs::rename(&temporary, &self.path));
        if let Err(error) = saved {
            // The rename failed, so the temporary copy is only clutter.
            let _ = std::fs::remove_file(&temporary);
            tracing::warn!(%error, "could not save the conversation");
        }
    }
}

/** Moves the oldest whole exchanges into the digest until the rest fit, and
drops the oldest digest lines past the limit. The newest exchange stays whole. */
fn compact(file: &mut HistoryFile) {
    while file.turns.len() > 1
        && (file.turns.len() > WHOLE_TURNS || whole_chars(&file.turns) > WHOLE_CHARS)
    {
        let oldest = file.turns.remove(0);
        file.digest.push(DigestLine {
            text: digest_text(&oldest),
            at: oldest.at,
        });
    }
    if file.digest.len() > DIGEST_LINES {
        let extra = file.digest.len() - DIGEST_LINES;
        file.digest.drain(..extra);
    }
}

fn whole_chars(turns: &[Turn]) -> usize {
    turns
        .iter()
        .map(|turn| turn.asked.chars().count() + turn.replied.chars().count())
        .sum()
}

/// One exchange as a digest line: the request and the answer, each clipped.
fn digest_text(turn: &Turn) -> String {
    let asked = clip(&turn.asked);
    if turn.replied.is_empty() {
        format!("asked \"{asked}\"")
    } else {
        format!(
            "asked \"{asked}\"; you answered \"{}\"",
            clip(&turn.replied)
        )
    }
}

/// The text on one line, cut to `DIGEST_CLIP` characters with "..." when longer.
fn clip(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = flat.chars();
    let kept: String = chars.by_ref().take(DIGEST_CLIP).collect();
    if chars.next().is_some() {
        format!("{}...", kept.trim_end())
    } else {
        kept
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// How long ago `at` was, in plain words.
fn ago(now: u64, at: u64) -> String {
    let age = now.saturating_sub(at);
    let (amount, unit) = match age {
        0..=59 => return "just now".to_owned(),
        60..=3_599 => (age / 60, "minute"),
        3_600..=86_399 => (age / 3_600, "hour"),
        _ => (age / 86_400, "day"),
    };
    let plural = if amount == 1 { "" } else { "s" };
    format!("{amount} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
    }

    #[test]
    fn a_first_request_goes_out_unchanged() {
        let history = History::in_memory();
        assert_eq!(history.with_context("Open Notepad", at(0)), "Open Notepad");
        assert!(history.is_empty());
    }

    #[test]
    fn a_follow_up_carries_the_earlier_turns_in_order_and_the_request_last() {
        let history = History::in_memory();
        history.remember("Open Notepad", "Notepad is open.", at(0));
        history.remember("Type hello", "Typed it.", at(10));
        let prompt = history.with_context("Now save it", at(20));
        let first = prompt.find("User: Open Notepad").unwrap();
        let second = prompt.find("User: Type hello").unwrap();
        assert!(first < second);
        assert!(prompt.contains("You: Notepad is open.\n"));
        assert!(prompt.ends_with("New request:\nNow save it"));
        assert!(!prompt.contains("Older, in brief"));
    }

    #[test]
    fn older_turns_fold_into_a_dated_digest_and_the_newest_stay_whole() {
        let history = History::in_memory();
        for index in 0..10u64 {
            history.remember(
                &format!("ask {index}"),
                &format!("answer {index}"),
                at(index * 3_600),
            );
        }
        assert_eq!(history.exchanges(), 10);
        let prompt = history.with_context("next", at(2 * 86_400));
        let digest = prompt.find("Older, in brief").unwrap();
        let recent = prompt.find("Recent:").unwrap();
        assert!(digest < recent);
        assert!(prompt.contains("asked \"ask 0\"; you answered \"answer 0\""));
        assert!(prompt.contains("days ago"), "{prompt}");
        assert!(prompt.contains("User: ask 9\n"));
        assert!(!prompt.contains("User: ask 3\n"));
        assert!(prompt.contains("User: ask 4\n"));
    }

    #[test]
    fn long_exchanges_are_folded_early_but_the_newest_always_goes_whole() {
        let history = History::in_memory();
        let long = "word ".repeat(WHOLE_CHARS / 5);
        history.remember(&long, "ok", at(0));
        history.remember(&long, "ok", at(1));
        let prompt = history.with_context("next", at(2));
        assert!(prompt.contains(&format!("User: {}\n", long.trim())));
        assert_eq!(prompt.matches("User: ").count(), 1);
        assert!(prompt.contains("...\""), "the folded one is clipped");
    }

    #[test]
    fn the_digest_keeps_only_its_newest_lines() {
        let mut file = HistoryFile::default();
        for index in 0..(DIGEST_LINES + WHOLE_TURNS + 5) {
            file.turns.push(Turn {
                asked: format!("ask {index}"),
                replied: String::new(),
                at: index as u64,
            });
            compact(&mut file);
        }
        assert_eq!(file.digest.len(), DIGEST_LINES);
        assert_eq!(file.turns.len(), WHOLE_TURNS);
        assert_eq!(file.digest[0].text, "asked \"ask 5\"");
    }

    #[test]
    fn the_conversation_survives_a_restart_and_starting_fresh_deletes_it() {
        let folder = std::env::temp_dir().join(format!("dendri-history-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("conversation.json");
        let history = History::open(&path);
        history.remember("Open Notepad", "Done.", at(0));
        let reopened = History::open(&path);
        assert!(reopened
            .with_context("next", at(5))
            .contains("User: Open Notepad"));
        reopened.clear();
        assert!(reopened.is_empty());
        assert!(!path.exists());
        assert!(History::open(&path).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_damaged_file_is_set_aside_instead_of_overwritten() {
        let folder =
            std::env::temp_dir().join(format!("dendri-history-bad-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("conversation.json");
        std::fs::write(&path, "not json").unwrap();
        let history = History::open(&path);
        assert!(history.is_empty());
        assert!(path.with_extension("unreadable.json").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn ages_read_in_plain_words() {
        assert_eq!(ago(100, 90), "just now");
        assert_eq!(ago(3_600, 0), "1 hour ago");
        assert_eq!(ago(3 * 86_400, 0), "3 days ago");
        assert_eq!(ago(0, 100), "just now");
    }
}
