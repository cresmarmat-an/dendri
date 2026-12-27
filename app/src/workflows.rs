/*!
    Saved workflows. When the same kind of task works twice, meaning the same
    tools in the same order, Dendri offers to keep it. The two requests are
    compared word by word: what they share stays, and what differs becomes a
    blank the user fills in the next time, such as the name or the message.
    A workflow can also be written by hand, and run by itself on a schedule.
*/

use chrono::{NaiveDate, NaiveDateTime};
use dendri_agent::plans::{timing, Timing};
use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

use crate::activity::Source;
use crate::task::Task;

/// Fewest steps a finished task needs before it is worth saving.
const FEWEST_STEPS: usize = 2;
/// Finished tasks kept to compare new ones with.
const RECENT_KEPT: usize = 20;
/// Steps of the earlier run told to the model when a workflow runs again.
const STEPS_TOLD: usize = 30;

/// One piece of a workflow's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Words(String),
    /// A blank, with an example of what went there before.
    Blank {
        example: String,
    },
}

/// A task the user chose to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub name: String,
    pub parts: Vec<Part>,
    /// What each step did the last time it worked, in order; none for one the user wrote.
    #[serde(default)]
    pub steps: Vec<String>,
    /// When it runs by itself, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
}

/// When a workflow runs by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// Names it in notifications, which may be answered much later.
    pub id: u64,
    pub timing: Timing,
    /// Ask before each time it starts.
    pub ask_first: bool,
    pub on: bool,
    /// The next time; nothing once it is over.
    pub next: Option<NaiveDateTime>,
}

impl Schedule {
    pub fn new(id: u64, timing: Timing, ask_first: bool, now: NaiveDateTime) -> Self {
        let next = timing.next_after(now);
        Self {
            id,
            timing,
            ask_first,
            on: next.is_some(),
            next,
        }
    }

    /// Goes on to the first time after `now`; one that ran its only time is over.
    pub fn move_on(&mut self, now: NaiveDateTime) {
        self.next = self.timing.next_after(now);
        self.on = self.next.is_some();
    }

    /// Switches it on or off. Times that passed while it was off are not made up for.
    pub fn switch(&mut self, on: bool, now: NaiveDateTime) {
        self.next = self.timing.next_after(now);
        self.on = on && self.next.is_some();
    }
}

impl Workflow {
    /// A workflow the user wrote, with nothing learned from an earlier run.
    pub fn written(request: &str) -> Self {
        Self {
            name: request.to_owned(),
            parts: vec![Part::Words(request.to_owned())],
            steps: Vec::new(),
            schedule: None,
        }
    }

    /// When it was due, if its time came by `now`.
    pub fn due(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let schedule = self.schedule.as_ref().filter(|schedule| schedule.on)?;
        schedule.next.filter(|next| *next <= now)
    }

    /// The task that runs it with `fill` in its blanks.
    pub fn task(&self, fill: &[String], source: Source) -> Task {
        Task {
            prompt: self.prompt(fill),
            asked: self.request(fill),
            source,
        }
    }

    /// How many blanks the request has.
    pub fn blanks(&self) -> usize {
        self.parts
            .iter()
            .filter(|part| matches!(part, Part::Blank { .. }))
            .count()
    }

    /// The request with `fill` in its blanks, in order; an empty fill keeps the example.
    pub fn request(&self, fill: &[String]) -> String {
        let mut blank = 0;
        let words: Vec<String> = self
            .parts
            .iter()
            .map(|part| match part {
                Part::Words(words) => words.clone(),
                Part::Blank { example } => {
                    let given = fill.get(blank).map(|text| text.trim()).unwrap_or_default();
                    blank += 1;
                    if given.is_empty() {
                        example.clone()
                    } else {
                        given.to_owned()
                    }
                }
            })
            .filter(|words| !words.is_empty())
            .collect();
        words.join(" ")
    }

    /// The request as the user sees it, blanks shown as their number in brackets.
    pub fn shape(&self) -> String {
        let mut blank = 0;
        let words: Vec<String> = self
            .parts
            .iter()
            .map(|part| match part {
                Part::Words(words) => words.clone(),
                Part::Blank { .. } => {
                    blank += 1;
                    format!("[{blank}]")
                }
            })
            .collect();
        words.join(" ")
    }

    /// What Dendri sends to run it with `fill`.
    fn prompt(&self, fill: &[String]) -> String {
        if self.steps.is_empty() {
            return self.request(fill);
        }
        let steps: Vec<String> = self
            .steps
            .iter()
            .take(STEPS_TOLD)
            .enumerate()
            .map(|(index, step)| format!("{}. {step}", index + 1))
            .collect();
        format!(
            "{}\n\n(This is the user's saved workflow \"{}\". These steps worked before:\n{}\nFollow them where they still fit, and adapt where the screen is different.)",
            self.request(fill),
            self.name,
            steps.join("\n")
        )
    }
}

/// The user's saved workflows, kept with the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowSettings {
    /// Offer to save tasks that work twice.
    pub offer: bool,
    pub saved: Vec<Workflow>,
    /// Shapes the user said no to, so they are not offered again.
    pub declined: Vec<String>,
}

impl Default for WorkflowSettings {
    fn default() -> Self {
        Self {
            offer: true,
            saved: Vec::new(),
            declined: Vec::new(),
        }
    }
}

impl SettingsSection for WorkflowSettings {
    const KEY: &'static str = "workflows";
}

impl WorkflowSettings {
    /// An id for a new schedule, counted from the clock so an old notification never means a newer one.
    pub fn new_id(&self, now: NaiveDateTime) -> u64 {
        let newest = self
            .saved
            .iter()
            .filter_map(|saved| saved.schedule.as_ref())
            .map(|schedule| schedule.id)
            .max()
            .unwrap_or_default();
        u64::try_from(now.and_utc().timestamp_millis())
            .unwrap_or_default()
            .max(newest + 1)
    }

    /// Saves `workflow` to run by itself, and returns its schedule's id.
    pub fn plan(
        &mut self,
        mut workflow: Workflow,
        timing: Timing,
        ask_first: bool,
        now: NaiveDateTime,
    ) -> u64 {
        let id = self.new_id(now);
        workflow.schedule = Some(Schedule::new(id, timing, ask_first, now));
        self.saved.push(workflow);
        id
    }

    /// The workflow whose schedule has this id.
    pub fn scheduled(&self, id: u64) -> Option<&Workflow> {
        self.saved
            .iter()
            .find(|workflow| workflow.schedule.as_ref().is_some_and(|s| s.id == id))
    }

    /// What runs by itself, one line each, for the model to tell the user.
    pub fn in_words(&self, today: NaiveDate) -> Vec<String> {
        self.saved
            .iter()
            .filter_map(|workflow| {
                let schedule = workflow.schedule.as_ref().filter(|schedule| schedule.on)?;
                let when = timing::in_words(&schedule.timing, today);
                Some(format!("{}: {when}", workflow.request(&[])))
            })
            .collect()
    }
}

/// A task that finished well, kept for comparing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub request: String,
    pub tools: Vec<String>,
    pub steps: Vec<String>,
}

/// Finished tasks of this session, newest last.
#[derive(Debug, Default)]
pub struct Recent {
    tasks: Vec<Finished>,
}

impl Recent {
    /** Keeps `task` and returns a workflow to offer when an earlier task used
    the same tools in the same order and nothing saved or declined matches it. */
    pub fn add(&mut self, task: Finished, settings: &WorkflowSettings) -> Option<Workflow> {
        if task.tools.len() < FEWEST_STEPS || task.request.trim().is_empty() {
            return None;
        }
        let offer = self
            .tasks
            .iter()
            .rev()
            .find(|earlier| earlier.tools == task.tools)
            .map(|earlier| workflow_from(&earlier.request, &task))
            .filter(|offer| {
                let shape = offer.shape();
                !settings.declined.contains(&shape)
                    && !settings.saved.iter().any(|saved| saved.shape() == shape)
            });
        self.tasks.push(task);
        if self.tasks.len() > RECENT_KEPT {
            self.tasks.remove(0);
        }
        offer
    }
}

fn workflow_from(earlier: &str, task: &Finished) -> Workflow {
    let parts = parts(earlier, &task.request);
    let mut workflow = Workflow {
        name: String::new(),
        parts,
        steps: task.steps.clone(),
        schedule: None,
    };
    workflow.name = workflow.shape();
    workflow
}

/** Splits two requests into the words they share and blanks where they differ,
using the longest run of words in common. The newer request gives the examples. */
pub fn parts(earlier: &str, newer: &str) -> Vec<Part> {
    let old: Vec<&str> = earlier.split_whitespace().collect();
    let new: Vec<&str> = newer.split_whitespace().collect();
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    // common[i][j]: words in common between old[i..] and new[j..].
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if same(old[i], new[j]) {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut parts = Vec::new();
    let mut shared: Vec<&str> = Vec::new();
    let mut differs: Vec<&str> = Vec::new();
    let mut blank_open = false;
    let (mut i, mut j) = (0, 0);
    let flush_shared = |shared: &mut Vec<&str>, parts: &mut Vec<Part>| {
        if !shared.is_empty() {
            parts.push(Part::Words(shared.join(" ")));
            shared.clear();
        }
    };
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && same(old[i], new[j]) {
            if blank_open {
                parts.push(Part::Blank {
                    example: differs.join(" "),
                });
                differs.clear();
                blank_open = false;
            }
            shared.push(new[j]);
            i += 1;
            j += 1;
        } else {
            flush_shared(&mut shared, &mut parts);
            blank_open = true;
            if j < new.len() && (i == old.len() || common[i][j + 1] >= common[i + 1][j]) {
                differs.push(new[j]);
                j += 1;
            } else {
                i += 1;
            }
        }
    }
    flush_shared(&mut shared, &mut parts);
    if blank_open {
        parts.push(Part::Blank {
            example: differs.join(" "),
        });
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(request: &str, tools: &[&str]) -> Finished {
        Finished {
            request: request.into(),
            tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
            steps: vec!["Open Messenger".into(), "Type the message".into()],
        }
    }

    #[test]
    fn what_differs_between_two_requests_becomes_a_blank() {
        let parts = parts(
            "send hi to John on Messenger",
            "send good morning to Maria on Messenger",
        );
        assert_eq!(
            parts,
            vec![
                Part::Words("send".into()),
                Part::Blank {
                    example: "good morning".into()
                },
                Part::Words("to".into()),
                Part::Blank {
                    example: "Maria".into()
                },
                Part::Words("on Messenger".into()),
            ]
        );
    }

    #[test]
    fn the_same_request_twice_has_no_blanks() {
        assert_eq!(
            parts("clear my downloads folder", "Clear my downloads folder"),
            vec![Part::Words("Clear my downloads folder".into())]
        );
    }

    #[test]
    fn a_saved_workflow_fills_its_blanks_and_keeps_examples_when_empty() {
        let mut recent = Recent::default();
        let tools = ["open_app", "click", "type_text"];
        assert_eq!(
            recent.add(
                task("send hi to John on Messenger", &tools),
                &WorkflowSettings::default()
            ),
            None
        );
        let offer = recent
            .add(
                task("send hello to Maria on Messenger", &tools),
                &WorkflowSettings::default(),
            )
            .expect("the same tools twice is offered");
        assert_eq!(offer.shape(), "send [1] to [2] on Messenger");
        assert_eq!(offer.blanks(), 2);
        assert_eq!(
            offer.request(&["see you at 3".into(), "Ana".into()]),
            "send see you at 3 to Ana on Messenger"
        );
        assert_eq!(
            offer.request(&[String::new()]),
            "send hello to Maria on Messenger"
        );
        let task = offer.task(&["yo".into(), "Ben".into()], Source::Workflow);
        assert_eq!(task.asked, "send yo to Ben on Messenger");
        assert!(task.prompt.starts_with(&task.asked));
        assert!(task.prompt.contains("1. Open Messenger"));
    }

    fn at(day: u32, hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2027, 1, day)
            .and_then(|date| date.and_hms_opt(hour, 0, 0))
            .expect("a real time")
    }

    #[test]
    fn a_written_workflow_sends_only_its_words_and_can_be_scheduled() {
        let mut settings = WorkflowSettings::default();
        let now = at(4, 8);
        let first = settings.plan(
            Workflow::written("sort my Downloads"),
            Timing::once(at(4, 9)),
            true,
            now,
        );
        let second = settings.plan(
            Workflow::written("back up my photos"),
            Timing::once(at(4, 9)),
            true,
            now,
        );
        assert_ne!(first, second);
        let workflow = settings.scheduled(first).expect("just planned");
        assert_eq!(
            workflow.task(&[], Source::Schedule).prompt,
            "sort my Downloads"
        );
        assert_eq!(workflow.due(at(4, 8)), None);
        assert_eq!(workflow.due(at(4, 9)), Some(at(4, 9)));
        assert_eq!(settings.in_words(now.date()).len(), 2);
    }

    #[test]
    fn a_schedule_switched_off_is_not_due_and_makes_up_for_nothing() {
        let mut settings = WorkflowSettings::default();
        settings.plan(
            Workflow::written("sort my Downloads"),
            Timing {
                first: at(4, 9),
                repeat: timing::Repeat::Days(timing::EVERY_DAY.to_vec()),
            },
            true,
            at(4, 8),
        );
        let workflow = &mut settings.saved[0];
        if let Some(schedule) = &mut workflow.schedule {
            schedule.switch(false, at(4, 8));
        }
        assert_eq!(workflow.due(at(6, 9)), None);
        if let Some(schedule) = &mut workflow.schedule {
            schedule.switch(true, at(6, 10));
        }
        assert_eq!(workflow.due(at(6, 11)), None);
        assert_eq!(workflow.due(at(7, 9)), Some(at(7, 9)));
    }

    #[test]
    fn workflows_saved_by_an_earlier_version_still_open() {
        let old = r#"{"saved":[{"name":"a","parts":[{"words":"open notepad"}],"steps":["Open"]}]}"#;
        let settings: WorkflowSettings = serde_json::from_str(old).expect("still readable");
        assert_eq!(settings.saved[0].schedule, None);
        assert!(settings.offer);
    }

    #[test]
    fn different_tools_declined_shapes_and_short_tasks_are_not_offered() {
        let mut recent = Recent::default();
        let settings = WorkflowSettings {
            declined: vec!["send [1] to [2] on Messenger".into()],
            ..WorkflowSettings::default()
        };
        recent.add(
            task("send hi to John on Messenger", &["open_app", "click"]),
            &settings,
        );
        assert_eq!(
            recent.add(
                task("send hey to Bo on Messenger", &["open_app", "click"]),
                &settings
            ),
            None,
            "declined"
        );
        assert_eq!(
            recent.add(task("open notepad", &["open_app", "type_text"]), &settings),
            None,
            "other tools"
        );
        assert_eq!(
            recent.add(task("open notepad", &["open_app"]), &settings),
            None,
            "one step"
        );
    }
}
