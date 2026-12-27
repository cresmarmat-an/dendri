/*!
    What Dendri can look up when the user asks about something from before: the
    tasks in the history and the notes it kept. Only what fits the question goes
    to the model, never the whole history, and nothing when the user turned this
    off.
*/

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{Local, NaiveDate, NaiveTime, TimeDelta, TimeZone};

use crate::archive::tasks::{Ended, Task, Tasks, Wanted};
use crate::archive::{Archive, ArchiveError};
use crate::memory::{words, Memory};

/// Most tasks and notes one look returns.
const MOST_TASKS: usize = 8;
const MOST_NOTES: usize = 5;
/// Longest answer to one look, in characters, so a request stays about as small as any other.
const LONGEST: usize = 4_000;
/// Longest request, action and reply shown for one task, in characters.
const LONGEST_ASKED: usize = 240;
const LONGEST_ACTION: usize = 120;
const LONGEST_REPLY: usize = 320;
/// Most actions shown for one task, those that fit the question first.
const MOST_ACTIONS: usize = 6;
/// What stands where a text was not kept.
const LEFT_OUT: &str = "(left out because it looked like a secret)";

/// What to look for: everything given has to fit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Question {
    pub about: String,
    /// The first and last day, both included.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

/// The past, for looking things up. Clones share it.
#[derive(Clone)]
pub struct Past {
    tasks: Tasks,
    memory: Memory,
    allowed: Arc<AtomicBool>,
}

impl Past {
    pub fn new(archive: &Archive, allowed: bool) -> Self {
        Self {
            tasks: Tasks::new(archive.clone()),
            memory: Memory::new(archive.clone()),
            allowed: Arc::new(AtomicBool::new(allowed)),
        }
    }

    /// Whether the user lets Dendri look at earlier tasks.
    pub fn allow(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    /// What fits `question`, in words for the model.
    pub fn look_up(&self, question: &Question) -> Result<String, ArchiveError> {
        if !self.allowed.load(Ordering::Relaxed) {
            return Ok("The user does not let you look at earlier tasks. They can change that in Settings, History.".to_owned());
        }
        let about = words(&question.about);
        let wanted = Wanted {
            words: about.iter().cloned().collect::<Vec<_>>().join(" "),
            since: question.from.and_then(|day| start_of(Some(day))),
            until: question
                .to
                .and_then(|day| start_of(day.succ_opt()))
                .map(|next| next - 1),
        };
        let mut found: Vec<String> = Vec::new();
        for kept in self.tasks.closest(&wanted, MOST_TASKS)? {
            found.push(in_words(&kept.task, |text| {
                words(text).intersection(&about).next().is_some()
            }));
        }
        if self.memory.enabled() {
            for note in self.memory.closest(&question.about, MOST_NOTES)? {
                found.push(format!("Note about the user: {}", note.text));
            }
        }
        if found.is_empty() {
            return Ok(match self.tasks.count("")? {
                0 => "The history is empty.".to_owned(),
                many => format!(
                    "Nothing in the history fits that. It holds {many} tasks; try other words or other days."
                ),
            });
        }
        Ok(within(found, LONGEST))
    }
}

/// The first second of `day` where the user is.
fn start_of(day: Option<NaiveDate>) -> Option<i64> {
    let midnight = day?.and_time(NaiveTime::MIN);
    // Where the clocks skip midnight, the day starts an hour later.
    let start = (0..=1).find_map(|hour| {
        Local
            .from_local_datetime(&(midnight + TimeDelta::hours(hour)))
            .earliest()
    })?;
    Some(start.timestamp())
}

/// One task in a few lines, with the actions that `fits` ahead of the others.
fn in_words(task: &Task, fits: impl Fn(&str) -> bool) -> String {
    let when = Local
        .timestamp_opt(task.at, 0)
        .single()
        .map_or_else(String::new, |at| {
            at.format("%A, %Y-%m-%d %H:%M").to_string()
        });
    let asked = task.asked.as_deref().unwrap_or(LEFT_OUT);
    let mut lines = vec![format!("{when}, asked: {}", cut(asked, LONGEST_ASKED))];
    let done: Vec<&str> = task
        .actions
        .iter()
        .filter_map(|action| action.what.as_deref())
        .collect();
    let (mut shown, others): (Vec<&str>, Vec<&str>) = done.iter().partition(|what| fits(what));
    shown.extend(others);
    shown.truncate(MOST_ACTIONS);
    if !shown.is_empty() {
        let shown: Vec<String> = shown.iter().map(|what| cut(what, LONGEST_ACTION)).collect();
        lines.push(format!(
            "  Did {} of {} actions: {}",
            shown.len(),
            task.actions.len(),
            shown.join("; ")
        ));
    }
    let reply = cut(task.reply.as_deref().unwrap_or(LEFT_OUT), LONGEST_REPLY);
    let ended = match task.ended {
        Ended::Finished => "Answered",
        Ended::Stopped => "Stopped by the user",
        Ended::Failed => "Did not work",
    };
    lines.push(format!("  {ended}: {reply}"));
    lines.join("\n")
}

/// `text` on one line, cut to `most` characters.
fn cut(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most {
        return flat;
    }
    let mut kept: String = flat.chars().take(most).collect();
    kept.push('\u{2026}');
    kept
}

/// The first of `parts` that fit in `most` characters, each on lines of its own.
fn within(parts: Vec<String>, most: usize) -> String {
    let mut text = String::new();
    for part in parts {
        if !text.is_empty() && text.chars().count() + part.chars().count() > most {
            break;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&part);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tasks::{Action, Source};

    fn noon(day: NaiveDate) -> i64 {
        start_of(Some(day)).expect("a time") + 12 * 60 * 60
    }

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).expect("a date")
    }

    fn task(at: i64, asked: &str, actions: &[&str], reply: &str) -> Task {
        Task {
            at,
            took: 3,
            source: Source::Asked,
            asked: Some(asked.to_owned()),
            model: "Sonnet".into(),
            actions: actions
                .iter()
                .map(|what| Action {
                    tool: "click".into(),
                    what: Some((*what).to_owned()),
                    problem: None,
                })
                .collect(),
            reply: Some(reply.to_owned()),
            ended: Ended::Finished,
        }
    }

    fn past() -> (Past, Tasks, Memory) {
        let archive = Archive::in_memory().expect("an archive");
        let past = Past::new(&archive, true);
        (past, Tasks::new(archive.clone()), Memory::new(archive))
    }

    fn about(words: &str) -> Question {
        Question {
            about: words.into(),
            ..Question::default()
        }
    }

    #[test]
    fn only_what_fits_the_question_comes_back() {
        let (past, tasks, memory) = past();
        assert_eq!(
            past.look_up(&about("tax")),
            Ok("The history is empty.".into())
        );
        let steps = [
            "Open Excel",
            "Click File",
            "Click Open",
            "Click Recent",
            "Click Yes",
            "Click No",
            "Open budget-2026.xlsx",
        ];
        for task in [
            task(
                noon(day(11, 3)),
                "open last month's file",
                &steps,
                "It is open.",
            ),
            task(
                noon(day(11, 4)),
                "play some jazz",
                &["Open Spotify"],
                "Playing.",
            ),
        ] {
            tasks.add(&task).expect("kept");
        }
        memory
            .remember("Keeps the budget in Documents.")
            .expect("kept");
        let found = past
            .look_up(&about("what was that budget file?"))
            .expect("an answer");
        assert!(found.contains("2026-11-03 12:00, asked: open last month's file"));
        assert!(found.contains("Did 6 of 7 actions: Click File; Open budget-2026.xlsx"));
        assert!(found.contains("Note about the user: Keeps the budget"));
        assert!(!found.contains("jazz"));
        let nothing = past.look_up(&about("holiday photos")).expect("an answer");
        assert!(nothing.contains("holds 2 tasks"));
    }

    #[test]
    fn days_are_whole_and_need_no_words() {
        let (past, tasks, _) = past();
        for (month, date) in [(11, 2), (11, 3), (11, 4)] {
            let name = format!("task {date}");
            tasks
                .add(&task(noon(day(month, date)), &name, &[], "ok"))
                .expect("kept");
        }
        let question = Question {
            about: String::new(),
            from: Some(day(11, 3)),
            to: Some(day(11, 3)),
        };
        let found = past.look_up(&question).expect("an answer");
        assert!(found.contains("task 3") && !found.contains("task 2") && !found.contains("task 4"));
    }

    #[test]
    fn the_answer_stays_short_and_off_means_off() {
        let (past, tasks, memory) = past();
        let long = "invoice ".repeat(500);
        for at in 0..50 {
            tasks
                .add(&task(at, &long, &[long.as_str(); 30], &long))
                .expect("kept");
        }
        let found = past.look_up(&about("invoice")).expect("an answer");
        assert!(found.chars().count() <= LONGEST && !found.is_empty());

        memory
            .remember("Sends an invoice every Friday.")
            .expect("kept");
        memory.set_enabled(false).expect("saved");
        let found = past.look_up(&about("every Friday")).expect("an answer");
        assert!(!found.contains("Friday"));

        past.allow(false);
        let refused = past.look_up(&about("invoice")).expect("an answer");
        assert!(refused.contains("does not let you") && !refused.contains("invoice"));
    }
}
