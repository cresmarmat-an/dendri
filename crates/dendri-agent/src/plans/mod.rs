/*!
    Things for later: reminders, and tasks to run on a schedule. Both use the
    same timing. Tools add to these; the app watches the clock and acts on them.
*/

pub mod reminders;
pub mod said;
pub mod timing;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub use reminders::{Reminder, Reminders};
pub use timing::{Repeat, Timing};

/// A task the user asked Dendri to do on a schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTask {
    /// What to do, as a request.
    pub request: String,
    pub timing: Timing,
    /// Ask before each time it starts.
    pub ask_first: bool,
}

#[derive(Debug, Default)]
struct Tray {
    new: Vec<PlannedTask>,
    known: Vec<String>,
}

/** Scheduled tasks on their way to the app, which keeps them with the saved
workflows, and what the app has already, for the model to tell the user. */
#[derive(Debug, Clone, Default)]
pub struct PlannedTasks(Arc<Mutex<Tray>>);

impl PlannedTasks {
    fn tray(&self) -> MutexGuard<'_, Tray> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, task: PlannedTask) {
        self.tray().new.push(task);
    }

    /// Takes the tasks added since the last look.
    pub fn take(&self) -> Vec<PlannedTask> {
        std::mem::take(&mut self.tray().new)
    }

    /// Says what is scheduled now, one line each.
    pub fn publish(&self, known: Vec<String>) {
        self.tray().known = known;
    }

    pub fn known(&self) -> Vec<String> {
        self.tray().known.clone()
    }
}
