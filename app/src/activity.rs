/*!
    What Dendri was asked and what it did: one record for each task, with every
    click, keystroke and command in it, kept on this computer for the History
    page and for when the user asks about something from before. Text that looks
    like a password, key or code is left out before anything is written.
*/

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dendri_agent::archive::tasks::{Kept, Tasks, Wanted};
use dendri_agent::archive::{Archive, ArchiveError};
use dendri_agent::memory::looks_secret;
use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

pub use dendri_agent::archive::tasks::{Action, Ended, Source, Task as Record};

use crate::state::{Conversation, Outcome, Step, StepState};

/// Longest text kept for one request, reply or action, in characters.
const LONGEST_TEXT: usize = 2_000;
/// Most actions kept for one task.
const MOST_ACTIONS: usize = 200;

/// How long tasks stay in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepFor {
    #[default]
    Always,
    Year,
    ThreeMonths,
    Month,
}

impl KeepFor {
    /// Every choice with its name, the longest first.
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Always, "Always"),
        (Self::Year, "1 year"),
        (Self::ThreeMonths, "3 months"),
        (Self::Month, "1 month"),
    ];

    /// The moment tasks have to be newer than to stay, as of `now`; nothing when they all stay.
    pub fn since(self, now: i64) -> Option<i64> {
        const DAY: i64 = 24 * 60 * 60;
        let days = match self {
            Self::Always => return None,
            Self::Year => 365,
            Self::ThreeMonths => 91,
            Self::Month => 31,
        };
        Some(now - days * DAY)
    }
}

/// Whether to keep a history, how long, and whether Dendri may look things up in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivitySettings {
    pub keep: bool,
    pub keep_for: KeepFor,
    pub look_up: bool,
}

impl Default for ActivitySettings {
    fn default() -> Self {
        Self {
            keep: true,
            keep_for: KeepFor::default(),
            look_up: true,
        }
    }
}

impl SettingsSection for ActivitySettings {
    const KEY: &'static str = "history";
}

/// The record of the run that just ended in `conversation`.
pub fn record_of(
    conversation: &Conversation,
    asked: &str,
    source: Source,
    model: &str,
    at: i64,
    took: Duration,
) -> Option<Record> {
    let (outcome, _) = conversation.outcome?;
    let reply = conversation
        .error
        .as_deref()
        .unwrap_or(&conversation.reply)
        .trim();
    Some(Record {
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

/// What the History page shows: the newest tasks that fit, and how many fit.
#[derive(Debug, Default)]
pub struct Shown {
    pub tasks: Vec<Kept>,
    /// How many tasks fit, shown or not.
    pub fitting: usize,
}

/// What was asked for last and the answer, until something changes.
#[derive(Debug)]
struct Last {
    revision: u64,
    words: String,
    most: usize,
    shown: Rc<Shown>,
}

/// The history. Pages read and change it through a shared reference, like Dendri's memory.
pub struct Activity {
    tasks: Tasks,
    last: RefCell<Option<Last>>,
}

impl Activity {
    pub fn new(archive: Archive) -> Self {
        Self {
            tasks: Tasks::new(archive),
            last: RefCell::default(),
        }
    }

    /** The newest `most` tasks that hold every word of `words`. A page asks for
    this on every frame, so the archive is read only when something changed. */
    pub fn shown(&self, words: &str, most: usize) -> Rc<Shown> {
        let revision = self.tasks.revision();
        let mut last = self.last.borrow_mut();
        if let Some(last) = last
            .as_ref()
            .filter(|last| last.revision == revision && last.most == most && last.words == words)
        {
            return Rc::clone(&last.shown);
        }
        let shown = Rc::new(self.read(words, most).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read the history");
            Shown::default()
        }));
        *last = Some(Last {
            revision,
            words: words.to_owned(),
            most,
            shown: Rc::clone(&shown),
        });
        shown
    }

    fn read(&self, words: &str, most: usize) -> Result<Shown, ArchiveError> {
        let wanted = Wanted {
            words: words.to_owned(),
            ..Wanted::default()
        };
        Ok(Shown {
            tasks: self.tasks.newest(&wanted, most)?,
            fitting: self.tasks.count(words)?,
        })
    }

    /// How many tasks are kept.
    pub fn len(&self) -> usize {
        self.tasks.count("").unwrap_or_else(|error| {
            tracing::warn!(%error, "could not count the tasks in the history");
            0
        })
    }

    pub fn add(&self, record: &Record) -> Result<(), ArchiveError> {
        self.tasks.add(record)
    }

    pub fn delete(&self, id: i64) -> Result<(), ArchiveError> {
        self.tasks.delete(id)
    }

    /// Forgets every task.
    pub fn clear(&self) -> Result<(), ArchiveError> {
        self.tasks.clear()
    }

    /// How many tasks `keep_for` leaves no room for.
    pub fn too_old(&self, keep_for: KeepFor, now: i64) -> usize {
        let Some(since) = keep_for.since(now) else {
            return 0;
        };
        self.tasks.count_before(since).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not count older tasks");
            0
        })
    }

    /// Deletes the tasks `keep_for` leaves no room for.
    pub fn tidy(&self, keep_for: KeepFor, now: i64) -> Result<(), ArchiveError> {
        if let Some(since) = keep_for.since(now) {
            let deleted = self.tasks.delete_before(since)?;
            if deleted > 0 {
                tracing::info!(deleted, "deleted older tasks from the history");
            }
        }
        Ok(())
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
            record_of(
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
        let record = record_of(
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

    fn activity() -> Activity {
        Activity::new(Archive::in_memory().expect("an archive"))
    }

    fn asked(shown: &Shown) -> Vec<&str> {
        shown
            .tasks
            .iter()
            .filter_map(|kept| kept.task.asked.as_deref())
            .collect()
    }

    #[test]
    fn the_page_sees_each_change_at_once() {
        let activity = activity();
        assert_eq!(activity.len(), 0);
        for (at, name) in [(1, "open the map"), (2, "open Excel"), (3, "play jazz")] {
            activity.add(&record(at, name)).expect("kept");
        }
        let shown = activity.shown("open", 1);
        assert_eq!(asked(&shown), ["open Excel"]);
        assert_eq!((shown.fitting, activity.len()), (2, 3));
        assert!(Rc::ptr_eq(&shown, &activity.shown("open", 1)));
        activity.delete(shown.tasks[0].id).expect("deleted");
        assert_eq!(asked(&activity.shown("open", 1)), ["open the map"]);
        activity.clear().expect("cleared");
        assert_eq!(activity.len(), 0);
    }

    #[test]
    fn older_tasks_go_only_when_the_user_chose_so() {
        const DAY: i64 = 24 * 60 * 60;
        let now = 1_000 * DAY;
        let activity = activity();
        for (age, name) in [(400, "old"), (40, "newer"), (31, "a month"), (0, "now")] {
            activity.add(&record(now - age * DAY, name)).expect("kept");
        }
        activity.tidy(KeepFor::Always, now).expect("nothing to do");
        assert_eq!(activity.len(), 4);
        assert_eq!(activity.too_old(KeepFor::Always, now), 0);
        assert_eq!(activity.too_old(KeepFor::Month, now), 2);
        activity.tidy(KeepFor::Year, now).expect("tidied");
        assert_eq!(activity.len(), 3);
        activity.tidy(KeepFor::Month, now).expect("tidied");
        assert_eq!(asked(&activity.shown("", 9)), ["now", "a month"]);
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
