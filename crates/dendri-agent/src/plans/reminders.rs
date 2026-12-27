/*!
    Reminders, kept in a file on this computer. One that is due rings until the
    user says it is done or asks for it later. One that came due while Dendri
    was closed rings when Dendri starts again.
*/

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};

use super::timing::Timing;

/// Longest text of a reminder, in characters.
pub const LONGEST_TEXT: usize = 500;
/// Most reminders kept.
const MOST_KEPT: usize = 500;

/// One reminder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: u64,
    pub text: String,
    pub timing: Timing,
    /// When it rings next; later than its timing says after a snooze.
    pub next: NaiveDateTime,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReminderError {
    #[error("a reminder needs some text")]
    Empty,
    #[error("a reminder can be {LONGEST_TEXT} characters at most")]
    TooLong,
    #[error("that time has already passed")]
    Passed,
    #[error("there are {MOST_KEPT} reminders already; delete some first")]
    Full,
    #[error("there is no reminder {0}")]
    Unknown(u64),
    #[error("the reminder could not be saved: {0}")]
    Save(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    next_id: u64,
    reminders: Vec<Reminder>,
}

#[derive(Debug, Default)]
struct State {
    /// Nothing for reminders kept only in memory, as in tests.
    path: Option<PathBuf>,
    book: Book,
    /// Reminders ringing now, so each rings once.
    ringing: Vec<u64>,
}

/// Every reminder. Shared by the app and the tools.
#[derive(Debug, Clone, Default)]
pub struct Reminders(Arc<Mutex<State>>);

impl Reminders {
    /// Reads the reminders in `path`. A damaged file is set aside, not overwritten.
    pub fn open(path: &Path) -> Self {
        let book = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                let kept = path.with_extension("broken.json");
                let moved = std::fs::rename(path, &kept).is_ok();
                tracing::warn!(%error, moved, "the reminders could not be read and start empty");
                Book::default()
            }),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(%error, "could not read the reminders");
                }
                Book::default()
            }
        };
        Self(Arc::new(Mutex::new(State {
            path: Some(path.to_path_buf()),
            book,
            ringing: Vec::new(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every reminder, the soonest first.
    pub fn all(&self) -> Vec<Reminder> {
        let mut all = self.state().book.reminders.clone();
        all.sort_by_key(|reminder| (reminder.next, reminder.id));
        all
    }

    /// Adds a reminder that first rings after `now`.
    pub fn add(
        &self,
        text: &str,
        timing: Timing,
        now: NaiveDateTime,
    ) -> Result<Reminder, ReminderError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(ReminderError::Empty);
        }
        if text.chars().count() > LONGEST_TEXT {
            return Err(ReminderError::TooLong);
        }
        let next = timing.next_after(now).ok_or(ReminderError::Passed)?;
        let mut state = self.state();
        if state.book.reminders.len() >= MOST_KEPT {
            return Err(ReminderError::Full);
        }
        let id = state.book.next_id.max(1);
        let reminder = Reminder {
            id,
            text: text.to_owned(),
            timing,
            next,
        };
        state.book.next_id = id + 1;
        state.book.reminders.push(reminder.clone());
        state.save()?;
        Ok(reminder)
    }

    /// Deletes a reminder, repeating or not.
    pub fn remove(&self, id: u64) -> Result<(), ReminderError> {
        let mut state = self.state();
        let before = state.book.reminders.len();
        state.book.reminders.retain(|reminder| reminder.id != id);
        state.ringing.retain(|ringing| *ringing != id);
        if state.book.reminders.len() == before {
            return Err(ReminderError::Unknown(id));
        }
        state.save()
    }

    /// Reminders that came due by `now` and have not rung yet. Each is returned once.
    pub fn start_ringing(&self, now: NaiveDateTime) -> Vec<Reminder> {
        let mut state = self.state();
        let due: Vec<Reminder> = state
            .book
            .reminders
            .iter()
            .filter(|reminder| reminder.next <= now && !state.ringing.contains(&reminder.id))
            .cloned()
            .collect();
        state.ringing.extend(due.iter().map(|reminder| reminder.id));
        due
    }

    /// Reminders ringing now, the earliest first.
    pub fn ringing(&self) -> Vec<Reminder> {
        let state = self.state();
        let mut ringing: Vec<Reminder> = state
            .book
            .reminders
            .iter()
            .filter(|reminder| state.ringing.contains(&reminder.id))
            .cloned()
            .collect();
        ringing.sort_by_key(|reminder| (reminder.next, reminder.id));
        ringing
    }

    /// The user is done with it: a repeating one waits for its next time, the others go.
    pub fn done(&self, id: u64, now: NaiveDateTime) -> Result<(), ReminderError> {
        let next = self.change(id, |reminder| {
            let next = reminder.timing.next_after(now);
            if let Some(next) = next {
                reminder.next = next;
            }
            next
        })?;
        if next.is_none() {
            return self.remove(id);
        }
        Ok(())
    }

    /// Rings again after `wait`.
    pub fn snooze(
        &self,
        id: u64,
        wait: TimeDelta,
        now: NaiveDateTime,
    ) -> Result<(), ReminderError> {
        self.change(id, |reminder| reminder.next = now + wait)
    }

    fn change<R>(
        &self,
        id: u64,
        change: impl FnOnce(&mut Reminder) -> R,
    ) -> Result<R, ReminderError> {
        let mut state = self.state();
        let reminder = state
            .book
            .reminders
            .iter_mut()
            .find(|reminder| reminder.id == id)
            .ok_or(ReminderError::Unknown(id))?;
        let result = change(reminder);
        state.ringing.retain(|ringing| *ringing != id);
        state.save()?;
        Ok(result)
    }
}

impl State {
    /// Writes a new file and puts it in place, so a crash never leaves half of one.
    fn save(&self) -> Result<(), ReminderError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let failed = |error: &dyn std::fmt::Display| ReminderError::Save(error.to_string());
        let text = serde_json::to_string_pretty(&self.book).map_err(|error| failed(&error))?;
        let fresh = path.with_extension("new");
        std::fs::write(&fresh, text)
            .and_then(|()| std::fs::rename(&fresh, path))
            .map_err(|error| failed(&error))
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::super::timing::{Repeat, EVERY_DAY};
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .and_then(|date| date.and_hms_opt(hour, minute, 0))
            .expect("a real time")
    }

    #[test]
    fn a_reminder_rings_once_and_goes_when_it_is_done() {
        let reminders = Reminders::default();
        let call = reminders
            .add(" call Mom ", Timing::once(at(27, 15, 0)), at(27, 10, 0))
            .expect("it is kept");
        assert_eq!(call.text, "call Mom");
        assert!(reminders.start_ringing(at(27, 14, 59)).is_empty());
        assert_eq!(reminders.start_ringing(at(27, 15, 0)), vec![call.clone()]);
        assert!(reminders.start_ringing(at(27, 15, 1)).is_empty());
        assert_eq!(reminders.ringing().len(), 1);

        reminders
            .snooze(call.id, TimeDelta::minutes(10), at(27, 15, 1))
            .expect("it waits");
        assert!(reminders.ringing().is_empty());
        assert!(reminders.start_ringing(at(27, 15, 10)).is_empty());
        assert_eq!(reminders.start_ringing(at(27, 15, 11)).len(), 1);
        reminders.done(call.id, at(27, 15, 12)).expect("it is done");
        assert!(reminders.all().is_empty());
        assert_eq!(
            reminders.done(call.id, at(27, 15, 12)),
            Err(ReminderError::Unknown(call.id))
        );
    }

    #[test]
    fn a_repeating_reminder_waits_for_its_next_time() {
        let reminders = Reminders::default();
        let timing = Timing {
            first: at(27, 8, 0),
            repeat: Repeat::Days(EVERY_DAY.to_vec()),
        };
        let water = reminders
            .add("drink water", timing, at(26, 9, 0))
            .expect("it is kept");
        // Two days went by with the computer off: it rings once, then waits for the next morning.
        assert_eq!(reminders.start_ringing(at(29, 7, 0)).len(), 1);
        reminders.done(water.id, at(29, 7, 5)).expect("it is done");
        assert_eq!(reminders.all()[0].next, at(29, 8, 0));
        reminders.remove(water.id).expect("it is deleted");
        assert!(reminders.all().is_empty());
    }

    #[test]
    fn reminders_that_make_no_sense_are_refused() {
        let reminders = Reminders::default();
        let later = || Timing::once(at(28, 9, 0));
        let now = at(27, 9, 0);
        assert_eq!(reminders.add("  ", later(), now), Err(ReminderError::Empty));
        assert_eq!(
            reminders.add(&"a".repeat(LONGEST_TEXT + 1), later(), now),
            Err(ReminderError::TooLong)
        );
        assert_eq!(
            reminders.add("late", Timing::once(now), now),
            Err(ReminderError::Passed)
        );
        for _ in 0..MOST_KEPT {
            reminders.add("again", later(), now).expect("it is kept");
        }
        assert_eq!(
            reminders.add("again", later(), now),
            Err(ReminderError::Full)
        );
    }

    #[test]
    fn reminders_survive_a_restart_and_a_damaged_file_is_set_aside() {
        let folder = std::env::temp_dir().join(format!("dendri-reminders-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder is made");
        let file = folder.join("reminders.json");
        let now = at(27, 9, 0);
        let kept = Reminders::open(&file)
            .add("call Mom", Timing::once(at(27, 15, 0)), now)
            .expect("it is kept");
        let again = Reminders::open(&file);
        assert_eq!(again.all(), vec![kept.clone()]);
        let next = again
            .add("eat", Timing::once(at(27, 16, 0)), now)
            .expect("it is kept");
        assert!(next.id > kept.id);

        std::fs::write(&file, "{ cut short").expect("the file is damaged");
        assert!(Reminders::open(&file).all().is_empty());
        assert!(folder.join("reminders.broken.json").exists());
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }
}
