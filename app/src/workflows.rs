/*!
    Saved workflows. When the same kind of task works twice, meaning the same
    tools in the same order, Dendri offers to keep it. The two requests are
    compared word by word: what they share stays, and what differs becomes a
    blank the user fills in the next time, such as the name or the message.
*/

use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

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
    /// What each step did the last time it worked, in order.
    pub steps: Vec<String>,
}

impl Workflow {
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

    /// What Dendri sends to run it again with `fill`.
    pub fn prompt(&self, fill: &[String]) -> String {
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
        let prompt = offer.prompt(&["yo".into(), "Ben".into()]);
        assert!(prompt.starts_with("send yo to Ben on Messenger"));
        assert!(prompt.contains("1. Open Messenger"));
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
