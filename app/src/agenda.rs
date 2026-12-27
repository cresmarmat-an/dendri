/*!
    Watches the clock for scheduled workflows. When one is due, Dendri asks
    first, or, when the user said not to, waits for a quiet moment so it never
    starts under their hands. One that came due while Dendri was closed, or that
    found no quiet moment, is asked about instead of starting late unannounced.
*/

use std::time::Duration;

use chrono::{NaiveDateTime, TimeDelta};

use crate::workflows::WorkflowSettings;

/// How long the user has to be away from mouse and keyboard before a task starts by itself.
const QUIET: Duration = Duration::from_secs(60);
/// How late a task may start by itself; later than this, Dendri asks.
const LATEST: TimeDelta = TimeDelta::minutes(10);

/// What the user is doing, as far as starting a task goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presence {
    /// How long since they last touched the computer, when that is known.
    pub idle: Option<Duration>,
    pub locked: bool,
}

impl Presence {
    pub fn now() -> Self {
        Self {
            idle: dendri_desktop::presence::idle(),
            locked: dendri_desktop::presence::locked(),
        }
    }

    fn quiet(self) -> bool {
        !self.locked && self.idle.is_none_or(|idle| idle >= QUIET)
    }
}

/// A scheduled workflow whose time has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The schedule's id.
    pub id: u64,
    /// The task in words.
    pub task: String,
    /// When it was due.
    pub at: NaiveDateTime,
    ask: bool,
}

#[cfg(test)]
impl Due {
    /// A task waiting for a yes, for tests that show one.
    pub fn asked(id: u64, task: &str, at: NaiveDateTime) -> Self {
        Self {
            id,
            task: task.to_owned(),
            at,
            ask: true,
        }
    }
}

/// What to do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Ask(Due),
    Start(u64),
}

/// Scheduled workflows that are due and have not started.
#[derive(Debug, Default)]
pub struct Agenda {
    due: Vec<Due>,
}

impl Agenda {
    /// The tasks waiting for the user's yes.
    pub fn asking(&self) -> impl Iterator<Item = &Due> {
        self.due.iter().filter(|due| due.ask)
    }

    /// Whether any schedule in `workflows` has come due by `now`.
    pub fn has_news(workflows: &WorkflowSettings, now: NaiveDateTime) -> bool {
        workflows
            .saved
            .iter()
            .any(|workflow| workflow.due(now).is_some())
    }

    /** Takes up what came due in `workflows` and moves each schedule on to its
    next time. Returns what to do about each; `free` is whether Dendri has nothing else going on. */
    pub fn look(
        &mut self,
        workflows: &mut WorkflowSettings,
        now: NaiveDateTime,
        presence: impl FnOnce() -> Presence,
        free: bool,
    ) -> Vec<Next> {
        let mut next = Vec::new();
        for workflow in &mut workflows.saved {
            let Some(at) = workflow.due(now) else {
                continue;
            };
            let task = workflow.request(&[]);
            let Some(schedule) = &mut workflow.schedule else {
                continue;
            };
            schedule.move_on(now);
            let due = Due {
                id: schedule.id,
                task,
                at,
                ask: schedule.ask_first || now - at > LATEST,
            };
            // The same task still waiting from last time gives way to this one.
            self.due.retain(|waiting| waiting.id != due.id);
            if due.ask {
                next.push(Next::Ask(due.clone()));
            }
            self.due.push(due);
        }
        for due in self.due.iter_mut().filter(|due| !due.ask) {
            if now - due.at > LATEST {
                due.ask = true;
                next.push(Next::Ask(due.clone()));
            }
        }
        let waiting = self.due.iter().find(|due| !due.ask).map(|due| due.id);
        if let Some(id) = waiting.filter(|_| free && presence().quiet()) {
            self.drop_task(id);
            next.push(Next::Start(id));
        }
        next
    }

    /// The user answered, or the task started or was deleted.
    pub fn drop_task(&mut self, id: u64) {
        self.due.retain(|due| due.id != id);
    }

    /// Forgets waiting tasks whose schedule is gone or switched off.
    pub fn keep_to(&mut self, workflows: &WorkflowSettings) {
        self.due.retain(|due| {
            workflows
                .scheduled(due.id)
                .and_then(|workflow| workflow.schedule.as_ref())
                // One that ran its only time is off, yet still waits for its answer.
                .is_some_and(|schedule| schedule.on || schedule.next.is_none())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::Workflow;
    use dendri_agent::plans::{Repeat, Timing};

    const AWAY: Presence = Presence {
        idle: Some(Duration::from_secs(300)),
        locked: false,
    };
    const BUSY: Presence = Presence {
        idle: Some(Duration::from_secs(2)),
        locked: false,
    };

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2027, 1, day)
            .and_then(|date| date.and_hms_opt(hour, minute, 0))
            .expect("a real time")
    }

    /// One task every day at nine.
    fn daily(ask_first: bool) -> (WorkflowSettings, u64) {
        let timing = Timing {
            first: at(4, 9, 0),
            repeat: Repeat::Days(dendri_agent::plans::timing::EVERY_DAY.to_vec()),
        };
        let mut settings = WorkflowSettings::default();
        let id = settings.plan(
            Workflow::written("sort my Downloads"),
            timing,
            ask_first,
            at(4, 8, 0),
        );
        (settings, id)
    }

    #[test]
    fn a_due_task_asks_once_and_waits_for_the_answer() {
        let (mut settings, id) = daily(true);
        let mut agenda = Agenda::default();
        assert!(!Agenda::has_news(&settings, at(4, 8, 59)));
        assert!(agenda
            .look(&mut settings, at(4, 8, 59), || AWAY, true)
            .is_empty());
        let asked = agenda.look(&mut settings, at(4, 9, 0), || AWAY, true);
        assert!(matches!(&asked[..], [Next::Ask(due)] if due.id == id));
        assert!(agenda
            .look(&mut settings, at(4, 9, 1), || AWAY, true)
            .is_empty());
        assert_eq!(agenda.asking().count(), 1);
        agenda.look(&mut settings, at(5, 9, 0), || AWAY, true);
        assert_eq!(agenda.asking().count(), 1, "the new day replaces the old");
        agenda.drop_task(id);
        assert_eq!(agenda.asking().count(), 0);
    }

    #[test]
    fn without_asking_it_starts_only_in_a_quiet_moment() {
        let (mut settings, id) = daily(false);
        let mut agenda = Agenda::default();
        let locked = Presence {
            locked: true,
            ..AWAY
        };
        assert!(agenda
            .look(&mut settings, at(4, 9, 0), || BUSY, true)
            .is_empty());
        assert!(agenda
            .look(&mut settings, at(4, 9, 1), || locked, true)
            .is_empty());
        assert!(agenda
            .look(&mut settings, at(4, 9, 2), || AWAY, false)
            .is_empty());
        assert_eq!(
            agenda.look(&mut settings, at(4, 9, 3), || AWAY, true),
            vec![Next::Start(id)]
        );
        assert!(agenda
            .look(&mut settings, at(4, 9, 4), || AWAY, true)
            .is_empty());
    }

    #[test]
    fn a_task_with_no_quiet_moment_or_missed_while_closed_is_asked_about() {
        let (mut settings, _) = daily(false);
        let mut agenda = Agenda::default();
        agenda.look(&mut settings, at(4, 9, 0), || BUSY, true);
        let late = agenda.look(&mut settings, at(4, 9, 11), || AWAY, true);
        assert!(matches!(&late[..], [Next::Ask(_)]));

        let (mut settings, _) = daily(false);
        let mut agenda = Agenda::default();
        let missed = agenda.look(&mut settings, at(6, 12, 0), || AWAY, true);
        assert!(
            matches!(&missed[..], [Next::Ask(due)] if due.at == at(4, 9, 0)),
            "{missed:?}"
        );
        assert!(
            !Agenda::has_news(&settings, at(6, 12, 1)),
            "asked only once"
        );
    }

    #[test]
    fn deleting_or_switching_off_a_task_takes_its_question_away() {
        let (mut settings, _) = daily(true);
        let mut agenda = Agenda::default();
        agenda.look(&mut settings, at(4, 9, 0), || AWAY, true);
        agenda.keep_to(&settings);
        assert_eq!(agenda.asking().count(), 1);
        settings.saved.clear();
        agenda.keep_to(&settings);
        assert_eq!(agenda.asking().count(), 0);
    }

    #[test]
    fn a_task_for_one_time_still_waits_for_its_answer() {
        let mut settings = WorkflowSettings::default();
        settings.plan(
            Workflow::written("back up my photos"),
            Timing::once(at(4, 9, 0)),
            true,
            at(4, 8, 0),
        );
        let mut agenda = Agenda::default();
        agenda.look(&mut settings, at(4, 9, 0), || AWAY, true);
        agenda.keep_to(&settings);
        assert_eq!(agenda.asking().count(), 1);
        assert!(!Agenda::has_news(&settings, at(9, 9, 0)));
    }
}
