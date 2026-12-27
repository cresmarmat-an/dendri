/*!
    What Dendri was asked and what it did: one record for each task, with every
    click, keystroke and command in it, kept on this computer for the History
    page. Text that looks like a password, key or code is left out before
    anything is written.
*/

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dendri_agent::memory::looks_secret;
use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

use crate::state::{Conversation, Outcome, Step, StepState};

/// Tasks kept; older ones make room.
const MOST_KEPT: usize = 500;
/// The file is tidied once it holds this many more than that.
const SLACK: usize = 100;
/// Longest text kept for one request, reply or action, in characters.
const LONGEST_TEXT: usize = 2_000;
/// Most actions kept for one task.
const MOST_ACTIONS: usize = 200;

/// Whether to keep a history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivitySettings {
    pub keep: bool,
}

impl Default for ActivitySettings {
    fn default() -> Self {
        Self { keep: true }
    }
}

impl SettingsSection for ActivitySettings {
    const KEY: &'static str = "history";
}

/// What started a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Asked,
    Workflow,
    Schedule,
}

/// How a task ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Finished,
    Stopped,
    Failed,
}

/// One thing Dendri did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// The tool's name, such as `click`.
    pub tool: String,
    /// What it did; nothing when the text looked like a secret.
    pub what: Option<String>,
    /// Why it did not work, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// One task. Texts are missing where they looked like a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When it started, in seconds since 1970.
    pub at: i64,
    /// How long it took, in seconds.
    pub took: u64,
    #[serde(default)]
    pub source: Source,
    pub asked: Option<String>,
    /// The model that worked on it.
    pub model: String,
    pub actions: Vec<Action>,
    pub reply: Option<String>,
    pub ended: Ended,
}

impl Record {
    /// The record of the run that just ended in `conversation`.
    pub fn of(
        conversation: &Conversation,
        asked: &str,
        source: Source,
        model: &str,
        at: i64,
        took: Duration,
    ) -> Option<Self> {
        let (outcome, _) = conversation.outcome?;
        let reply = conversation
            .error
            .as_deref()
            .unwrap_or(&conversation.reply)
            .trim();
        Some(Self {
            at,
            took: took.as_secs(),
            source,
            asked: safe(asked),
            model: model.to_owned(),
            actions: conversation
                .steps()
                .take(MOST_ACTIONS)
                .map(action)
                .collect(),
            reply: safe(reply),
            ended: match outcome {
                Outcome::Finished => Ended::Finished,
                Outcome::Stopped => Ended::Stopped,
                Outcome::Failed => Ended::Failed,
            },
        })
    }
}

fn action(step: &Step) -> Action {
    Action {
        tool: step.tool.clone(),
        what: safe(&step.summary),
        problem: match &step.state {
            StepState::Failed(why) => Some(safe(why).unwrap_or_default()),
            StepState::Running | StepState::Done => None,
        },
    }
}

/// `text`, cut to a sensible length, or nothing when it looks like a secret.
fn safe(text: &str) -> Option<String> {
    if looks_secret(text) {
        return None;
    }
    let mut kept: String = text.chars().take(LONGEST_TEXT).collect();
    if kept.len() < text.len() {
        kept.push('\u{2026}');
    }
    Some(kept)
}

/// Every task kept, oldest first, and the file they are in.
#[derive(Debug, Default)]
struct Kept {
    records: Vec<Record>,
    file: Option<PathBuf>,
}

/// The history. Pages read and clear it through a shared reference, like Dendri's memory.
#[derive(Debug, Default)]
pub struct Activity(RefCell<Kept>);

impl Activity {
    /// Reads the history in `file`. A line that cannot be read is passed over.
    pub fn open(file: &Path) -> Self {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!(%error, "could not read the history");
                }
                String::new()
            }
        };
        let mut unreadable = 0;
        let mut records: Vec<Record> = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match serde_json::from_str(line) {
                Ok(record) => records.push(record),
                Err(_) => unreadable += 1,
            }
        }
        if unreadable > 0 {
            tracing::warn!(unreadable, "some of the history could not be read");
        }
        Self(RefCell::new(Kept {
            records,
            file: Some(file.to_path_buf()),
        }))
    }

    /// The newest `most` tasks, newest first.
    pub fn newest(&self, most: usize) -> Vec<Record> {
        let kept = self.0.borrow();
        kept.records.iter().rev().take(most).cloned().collect()
    }

    /// How many tasks are kept.
    pub fn len(&self) -> usize {
        self.0.borrow().records.len()
    }

    /// Adds a task at the end of the file.
    pub fn add(&self, record: Record) -> io::Result<()> {
        let mut kept = self.0.borrow_mut();
        kept.records.push(record);
        if kept.records.len() > MOST_KEPT + SLACK {
            let extra = kept.records.len() - MOST_KEPT;
            kept.records.drain(..extra);
            return kept.rewrite();
        }
        let Some(file) = &kept.file else {
            return Ok(());
        };
        let Some(newest) = kept.records.last() else {
            return Ok(());
        };
        let mut line = serde_json::to_string(newest)?;
        line.push('\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(line.as_bytes())
    }

    /// Forgets every task, here and on disk.
    pub fn clear(&self) -> io::Result<()> {
        let mut kept = self.0.borrow_mut();
        kept.records.clear();
        match kept.file.as_deref().map(std::fs::remove_file) {
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

impl Kept {
    /// Writes every record to a new file, then puts it in place, so a crash never loses the old one.
    fn rewrite(&self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut text = String::new();
        for record in &self.records {
            text.push_str(&serde_json::to_string(record)?);
            text.push('\n');
        }
        let fresh = file.with_extension("new");
        std::fs::write(&fresh, text)?;
        std::fs::rename(&fresh, file)
    }
}

#[cfg(test)]
mod tests {
    use dendri_agent::RunEvent;
    use tokio_util::sync::CancellationToken;

    use super::*;

    fn record(at: i64, asked: &str) -> Record {
        Record {
            at,
            took: 3,
            source: Source::Asked,
            asked: Some(asked.to_owned()),
            model: "Sonnet".into(),
            actions: Vec::new(),
            reply: Some("Done.".into()),
            ended: Ended::Finished,
        }
    }

    fn file(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("dendri-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder is made");
        folder.join("history.jsonl")
    }

    #[test]
    fn a_finished_run_becomes_a_record_without_its_secrets() {
        let mut conversation = Conversation::default();
        conversation.begin(CancellationToken::new());
        for (tool, summary, ok) in [
            ("click", "Click \"Save\"", true),
            ("type_text", "Type \"my password is hunter2\"", true),
            ("run_command", "Run dir", false),
        ] {
            conversation.apply(RunEvent::ToolStarted {
                tool: tool.into(),
                summary: summary.into(),
                intent: None,
            });
            conversation.apply(RunEvent::ToolFinished {
                ok,
                detail: "Declined".into(),
            });
        }
        assert_eq!(
            Record::of(
                &conversation,
                "save it",
                Source::Asked,
                "Sonnet",
                5,
                Duration::ZERO
            ),
            None,
            "a run that has not ended has no record"
        );
        conversation.finish(Ok("Saved.".into()));
        let record = Record::of(
            &conversation,
            "save it",
            Source::Workflow,
            "Sonnet",
            5,
            Duration::from_millis(2_900),
        )
        .expect("the run ended");
        assert_eq!(record.ended, Ended::Finished);
        assert_eq!((record.at, record.took), (5, 2));
        assert_eq!(record.asked.as_deref(), Some("save it"));
        assert_eq!(record.reply.as_deref(), Some("Saved."));
        assert_eq!(record.actions[0].what.as_deref(), Some("Click \"Save\""));
        assert_eq!(record.actions[1].what, None);
        assert_eq!(record.actions[2].problem.as_deref(), Some("Declined"));
    }

    #[test]
    fn history_lasts_across_starts_and_passes_over_a_damaged_line() {
        let file = file("history-lasts");
        let activity = Activity::open(&file);
        assert_eq!(activity.len(), 0);
        activity.add(record(1, "one")).expect("the task is kept");
        activity.add(record(2, "two")).expect("the task is kept");
        let mut text = std::fs::read_to_string(&file).expect("the file is there");
        text.push_str("{\"at\": 3, cut short\n");
        std::fs::write(&file, text).expect("the file is damaged");

        let again = Activity::open(&file);
        let newest = again.newest(10);
        assert_eq!(newest.len(), 2);
        assert_eq!(newest[0].asked.as_deref(), Some("two"));
        assert_eq!(again.newest(1).len(), 1);
        again.clear().expect("the history is cleared");
        assert_eq!(again.len(), 0);
        assert!(!file.exists());
        again.clear().expect("clearing it twice is fine");
        std::fs::remove_dir_all(file.parent().expect("a folder")).expect("the folder is removed");
    }

    #[test]
    fn the_oldest_tasks_make_room() {
        let file = file("history-room");
        let activity = Activity::open(&file);
        for at in 0..(MOST_KEPT + SLACK + 1) as i64 {
            activity.add(record(at, "again")).expect("the task is kept");
        }
        assert_eq!(activity.len(), MOST_KEPT);
        let again = Activity::open(&file);
        assert_eq!(again.len(), MOST_KEPT);
        assert_eq!(again.newest(1)[0].at, (MOST_KEPT + SLACK) as i64);
        std::fs::remove_dir_all(file.parent().expect("a folder")).expect("the folder is removed");
    }

    #[test]
    fn long_text_is_cut_and_secrets_are_dropped() {
        assert_eq!(safe(""), Some(String::new()));
        let long = "word ".repeat(LONGEST_TEXT);
        assert_eq!(
            safe(&long).map(|text| text.chars().count()),
            Some(LONGEST_TEXT + 1)
        );
        assert_eq!(safe("the api key is here"), None);
    }
}
