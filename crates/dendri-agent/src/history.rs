/*!
    One running conversation per installation, so "now save it" knows what
    "it" is today, tomorrow and after a restart. Every provider is called fresh
    for each request, so this is what makes talking back and forth work.

    The newest exchanges go with each request whole. Older ones are folded
    into a short digest, one clipped line each with how long ago it was, and
    the oldest digest lines are dropped, so requests stay fast and inside every
    program's context window however long the conversation runs.

    After a reply, the app asks the model in the background to sum the folded
    exchanges up into one short running summary (see `summary_job`), which
    then stands in for the digest lines it covers. Until it exists, or when
    asking fails, the trimmed digest lines go instead, so nothing waits on it.
    Both are labelled as old and possibly out of date, and the new request
    always comes last and wins, so a week-old remark cannot steer a fresh
    command.

    The conversation is kept in the archive on this computer and goes nowhere
    but to the program answering the request. Starting fresh deletes it. Text
    that looks like a password, key or code is used while Dendri is open and
    never written down. Facts worth keeping for good belong in `memory`, and
    everything Dendri did in the archive's tasks, not here.
*/

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension};

use serde::{Deserialize, Serialize};

use crate::archive::{Archive, ArchiveError};
use crate::memory::looks_secret;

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
/// Longest summary kept, in characters; a longer answer is cut.
const SUMMARY_CHARS: usize = 1_200;
/// Most characters of folded exchanges kept whole while they wait to be summed up.
const PENDING_CHARS: usize = 40_000;
/// What is written down in place of text that looks like a secret.
const LEFT_OUT: &str = "(left out because it looked like a password, key or code)";
/// What the model is asked to do with older exchanges.
const SUMMARY_TASK: &str = "You keep a short running summary of an earlier conversation between a user and Dendri, an assistant that works on their computer. Update the summary with the newer exchanges below. Keep what a later request may refer back to: names, files, folders, apps, websites, decisions, the user's preferences and anything left unfinished. Drop small talk and step by step detail. Write plain sentences in the third person, at most 120 words, with no heading and no preamble. Reply with the summary only, and do not use any tool.";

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
    /// Folding order, counted from 1, so the summary can say which lines it covers.
    #[serde(default)]
    number: u64,
}

/// A folded exchange kept whole until the summary covers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pending {
    number: u64,
    turn: Turn,
}

/// The model's summary of the folded exchanges up to and including `through`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Summary {
    text: String,
    through: u64,
    at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HistoryFile {
    digest: Vec<DigestLine>,
    turns: Vec<Turn>,
    /// How many exchanges have been folded so far.
    folded: u64,
    pending: Vec<Pending>,
    summary: Option<Summary>,
}

impl HistoryFile {
    /// Gives digest lines saved before lines were numbered a number of their own.
    fn number_old_lines(&mut self) {
        if self.digest.iter().all(|line| line.number > 0) {
            return;
        }
        for (index, line) in self.digest.iter_mut().enumerate() {
            line.number = index as u64 + 1;
        }
        self.folded = self.folded.max(self.digest.len() as u64);
    }

    /// The conversation as it is written down: without anything that looks like a secret.
    fn to_keep(&self) -> Self {
        let mut kept = self.clone();
        let turns = kept
            .turns
            .iter_mut()
            .chain(kept.pending.iter_mut().map(|pending| &mut pending.turn));
        for turn in turns {
            leave_out_secret(&mut turn.asked);
            leave_out_secret(&mut turn.replied);
        }
        for line in &mut kept.digest {
            leave_out_secret(&mut line.text);
        }
        kept.summary = kept.summary.filter(|summary| !looks_secret(&summary.text));
        kept
    }

    /// The highest folded exchange the summary covers, or 0 without one.
    fn summarized_through(&self) -> u64 {
        self.summary.as_ref().map_or(0, |summary| summary.through)
    }
}

fn leave_out_secret(text: &mut String) {
    if looks_secret(text) {
        LEFT_OUT.clone_into(text);
    }
}

/// Copies the conversation of an earlier version into the archive; false when it cannot be read.
pub(crate) fn take_in(connection: &Connection, text: &str) -> Result<bool, ArchiveError> {
    let Ok(mut file) = serde_json::from_str::<HistoryFile>(text) else {
        return Ok(false);
    };
    file.number_old_lines();
    if load(connection)?.is_none() {
        store(connection, &file)?;
    }
    Ok(true)
}

fn load(connection: &Connection) -> Result<Option<HistoryFile>, ArchiveError> {
    let state: Option<String> = connection
        .prepare_cached("SELECT state FROM conversation")?
        .query_row([], |row| row.get(0))
        .optional()?;
    Ok(state
        .map(|state| serde_json::from_str(&state))
        .transpose()?)
}

fn store(connection: &Connection, file: &HistoryFile) -> Result<(), ArchiveError> {
    connection
        .prepare_cached("INSERT OR REPLACE INTO conversation (id, state) VALUES (1, ?1)")?
        .execute([serde_json::to_string(&file.to_keep())?])?;
    Ok(())
}

/**
    Asks the model to sum up the folded exchanges the summary does not cover
    yet. Hand `question` to the model and the answer to `History::apply_summary`.
*/
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryJob {
    pub question: String,
    through: u64,
    /// Which conversation it was asked for; one that was cleared since takes no answer.
    conversation: u64,
}

struct State {
    archive: Archive,
    file: HistoryFile,
    /// Counts Start fresh, so a summary of a forgotten conversation is dropped.
    conversation: u64,
}

/// The conversation so far. Clones share it.
#[derive(Clone)]
pub struct History(Arc<Mutex<State>>);

impl History {
    /// The conversation kept in `archive`, or an empty one.
    pub fn new(archive: Archive) -> Self {
        let file = archive.read(load).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read the conversation; starting empty");
            None
        });
        Self(Arc::new(Mutex::new(State {
            archive,
            file: file.unwrap_or_default(),
            conversation: 0,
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

    /// Forgets the whole conversation, here and in the archive.
    pub fn clear(&self) -> Result<(), ArchiveError> {
        let mut state = self.state();
        state.archive.delete(|connection| {
            connection.execute("DELETE FROM conversation", [])?;
            Ok(())
        })?;
        state.archive.earlier().forget_conversation();
        state.file = HistoryFile::default();
        state.conversation += 1;
        Ok(())
    }

    /// How many exchanges the conversation holds, whole or folded.
    pub fn exchanges(&self) -> usize {
        let state = self.state();
        state.file.turns.len() + state.file.digest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exchanges() == 0
    }

    /** The question that sums up the folded exchanges the summary does not
    cover yet, or none when it covers them all. */
    pub fn summary_job(&self) -> Option<SummaryJob> {
        let state = self.state();
        let file = &state.file;
        let covered = file.summarized_through();
        let newer: Vec<&DigestLine> = file
            .digest
            .iter()
            .filter(|line| line.number > covered)
            .collect();
        let through = newer.last()?.number;
        let mut question = format!("{SUMMARY_TASK}\n\nCurrent summary:\n");
        match &file.summary {
            Some(summary) => question.push_str(&summary.text),
            None => question.push_str("(none yet)"),
        }
        question.push_str("\n\nNewer exchanges, oldest first:\n");
        for line in newer {
            // The whole exchange where it is still kept, else its clipped line.
            match file.pending.iter().find(|kept| kept.number == line.number) {
                Some(kept) => {
                    question.push_str(&format!("User: {}\n", kept.turn.asked));
                    if !kept.turn.replied.is_empty() {
                        question.push_str(&format!("Dendri: {}\n", kept.turn.replied));
                    }
                }
                None => question.push_str(&format!("({})\n", line.text)),
            }
        }
        Some(SummaryJob {
            question,
            through,
            conversation: state.conversation,
        })
    }

    /** Keeps the model's answer to `job` as the summary, unless the user
    started fresh since it was asked. An empty answer changes nothing. */
    pub fn apply_summary(&self, job: &SummaryJob, answer: &str, now: SystemTime) {
        let text = answer.trim();
        let mut state = self.state();
        if state.conversation != job.conversation || text.is_empty() {
            return;
        }
        if job.through <= state.file.summarized_through() {
            return;
        }
        state.file.summary = Some(Summary {
            text: clip_to(text, SUMMARY_CHARS),
            through: job.through,
            at: seconds(now),
        });
        state.file.pending.retain(|kept| kept.number > job.through);
        state.save();
    }

    /// `prompt` with the conversation so far in front of it, or unchanged when there is none.
    pub fn with_context(&self, prompt: &str, now: SystemTime) -> String {
        let state = self.state();
        let file = &state.file;
        if file.turns.is_empty() && file.digest.is_empty() && file.summary.is_none() {
            return prompt.to_owned();
        }
        let now = seconds(now);
        let mut text = String::from(
            "Earlier in this conversation (for context only; act on the new request, which comes last and wins):\n",
        );
        let covered = file.summarized_through();
        let unsummarized: Vec<&DigestLine> = file
            .digest
            .iter()
            .filter(|line| line.number > covered)
            .collect();
        if let Some(summary) = &file.summary {
            text.push_str(&format!(
                "Older, summed up {}, and possibly out of date:\n{}\n",
                ago(now, summary.at),
                summary.text
            ));
        }
        if !unsummarized.is_empty() {
            let heading = if file.summary.is_some() {
                "Since that summary, in brief:\n"
            } else {
                "Older, in brief, and possibly out of date:\n"
            };
            text.push_str(heading);
            for line in unsummarized {
                text.push_str(&format!("- {}: {}\n", ago(now, line.at), line.text));
            }
        }
        if file.summary.is_some() || !file.digest.is_empty() {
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
    fn save(&self) {
        let saved = self
            .archive
            .delete(|connection| store(connection, &self.file));
        if let Err(error) = saved {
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
        file.folded += 1;
        file.digest.push(DigestLine {
            text: digest_text(&oldest),
            at: oldest.at,
            number: file.folded,
        });
        file.pending.push(Pending {
            number: file.folded,
            turn: oldest,
        });
    }
    if file.digest.len() > DIGEST_LINES {
        let extra = file.digest.len() - DIGEST_LINES;
        file.digest.drain(..extra);
    }
    // Whole exchanges past the limit wait as their clipped digest lines instead.
    while file.pending.len() > DIGEST_LINES
        || (file.pending.len() > 1 && whole_chars_pending(&file.pending) > PENDING_CHARS)
    {
        file.pending.remove(0);
    }
}

fn whole_chars_pending(pending: &[Pending]) -> usize {
    pending
        .iter()
        .map(|kept| kept.turn.asked.chars().count() + kept.turn.replied.chars().count())
        .sum()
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
    clip_to(&flat, DIGEST_CLIP)
}

/// `text` cut to `limit` characters with "..." when longer.
fn clip_to(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(limit).collect();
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
    use crate::archive::test_support::Folder;
    use crate::archive::EarlierFiles;
    use std::time::Duration;

    fn history() -> History {
        History::new(Archive::in_memory().expect("an archive"))
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
    }

    #[test]
    fn a_first_request_goes_out_unchanged() {
        let history = history();
        assert_eq!(history.with_context("Open Notepad", at(0)), "Open Notepad");
        assert!(history.is_empty());
    }

    #[test]
    fn a_follow_up_carries_the_earlier_turns_in_order_and_the_request_last() {
        let history = history();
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
        let history = history();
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
        let history = history();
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
        let folder = Folder::new("history");
        let open = || {
            let file = folder.file("dendri.db");
            History::new(Archive::open(&file, &EarlierFiles::none()).expect("the archive opens"))
        };
        open().remember("Open Notepad", "Done.", at(0));
        let reopened = open();
        assert!(reopened
            .with_context("next", at(5))
            .contains("User: Open Notepad"));
        assert!(folder.holds("Open Notepad"));
        reopened.clear().expect("deleted");
        assert!(reopened.is_empty());
        assert!(!folder.holds("Open Notepad"));
        assert!(open().is_empty());
    }

    #[test]
    fn secrets_are_used_while_dendri_is_open_and_never_written_down() {
        let folder = Folder::new("history-secret");
        let file = folder.file("dendri.db");
        let open = || {
            History::new(Archive::open(&file, &EarlierFiles::none()).expect("the archive opens"))
        };
        let history = open();
        let secret = "log in with password hunter2";
        history.remember(secret, "You are in.", at(0));
        assert!(history.with_context("next", at(5)).contains(secret));
        for index in 0..10 {
            history.remember(&format!("ask {index}"), "ok", at(index));
        }
        let job = history.summary_job().expect("some are folded");
        history.apply_summary(&job, "The password is hunter2.", at(20));
        assert!(!folder.holds("hunter2"));
        let after = open().with_context("next", at(30));
        assert!(after.contains("User: ask 9") && !after.contains("hunter2"));
    }

    /// A conversation with ten exchanges, the oldest four of them folded.
    fn folded_history() -> History {
        let history = history();
        for index in 0..10u64 {
            history.remember(
                &format!("ask {index}"),
                &format!("answer {index}"),
                at(index * 60),
            );
        }
        history
    }

    #[test]
    fn folded_exchanges_are_summed_up_from_their_whole_text() {
        let history = folded_history();
        let job = history.summary_job().expect("four exchanges are folded");
        assert!(job.question.starts_with(SUMMARY_TASK));
        assert!(job.question.contains("(none yet)"));
        assert!(job.question.contains("User: ask 0\nDendri: answer 0\n"));
        assert!(job.question.contains("User: ask 3\n"));
        assert!(
            !job.question.contains("User: ask 4\n"),
            "still whole in the prompt"
        );
        history.apply_summary(&job, "  The user opened four things.  ", at(700));
        assert!(
            history.summary_job().is_none(),
            "everything folded is covered"
        );
        let prompt = history.with_context("next", at(800));
        assert!(prompt.contains("Older, summed up 1 minute ago, and possibly out of date:\nThe user opened four things.\n"));
        assert!(
            !prompt.contains("asked \"ask 0\""),
            "the summary stands in for its lines"
        );
        assert!(prompt.contains("User: ask 9\n"));
    }

    #[test]
    fn lines_folded_after_the_summary_go_in_brief_until_the_next_one() {
        let history = folded_history();
        let job = history.summary_job().unwrap();
        history.apply_summary(&job, "Earlier things.", at(700));
        history.remember("ask 10", "answer 10", at(800));
        let prompt = history.with_context("next", at(900));
        assert!(prompt.contains("Since that summary, in brief:\n"));
        assert!(prompt.contains("asked \"ask 4\"; you answered \"answer 4\""));
        let next = history.summary_job().unwrap();
        assert!(next.question.contains("Earlier things."));
        assert!(next.question.contains("User: ask 4\n"));
    }

    #[test]
    fn without_a_summary_the_trimmed_lines_go_instead() {
        let history = folded_history();
        let prompt = history.with_context("next", at(700));
        assert!(prompt.contains("Older, in brief, and possibly out of date:\n"));
        assert!(!prompt.contains("summed up"));
        let job = history.summary_job().unwrap();
        history.apply_summary(&job, "   ", at(700));
        assert!(
            history.summary_job().is_some(),
            "an empty answer changes nothing"
        );
    }

    #[test]
    fn a_summary_asked_before_starting_fresh_is_dropped() {
        let history = folded_history();
        let job = history.summary_job().unwrap();
        history.clear().expect("deleted");
        history.apply_summary(&job, "Old things.", at(700));
        assert!(history.is_empty());
        assert_eq!(history.with_context("next", at(800)), "next");
    }

    #[test]
    fn a_long_summary_is_cut() {
        let history = folded_history();
        let job = history.summary_job().unwrap();
        history.apply_summary(&job, &"word ".repeat(1_000), at(700));
        let prompt = history.with_context("next", at(800));
        let summary_line = prompt.lines().nth(2).unwrap();
        assert!(summary_line.chars().count() <= SUMMARY_CHARS + 3);
    }

    #[test]
    fn digest_lines_saved_before_numbering_get_numbers() {
        let mut file = HistoryFile {
            digest: vec![
                DigestLine {
                    text: "asked \"a\"".into(),
                    at: 1,
                    number: 0,
                },
                DigestLine {
                    text: "asked \"b\"".into(),
                    at: 2,
                    number: 0,
                },
            ],
            ..HistoryFile::default()
        };
        file.number_old_lines();
        assert_eq!(file.digest[1].number, 2);
        assert_eq!(file.folded, 2);
    }

    #[test]
    fn ages_read_in_plain_words() {
        assert_eq!(ago(100, 90), "just now");
        assert_eq!(ago(3_600, 0), "1 hour ago");
        assert_eq!(ago(3 * 86_400, 0), "3 days ago");
        assert_eq!(ago(0, 100), "just now");
    }
}
