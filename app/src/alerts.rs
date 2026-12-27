/*!
    Windows notifications: a long task finished, Dendri needs a yes, a reminder
    is due, or it is time for a scheduled task. What the user presses on one
    comes back as an `AlertAnswer`.
*/

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dendri_core::i18n::t;
use dendri_core::SettingsSection;
use dendri_desktop::notify::{Choice, Notification, Notifications};
use serde::{Deserialize, Serialize};

use crate::events::{Notifier, UiEvent};

/// The picture shown with the zip copy's notifications.
const ICON: &[u8] = include_bytes!("../../assets/brand/icon.png");
/// Longest text on a notification, in characters; Windows shows about four lines.
const LONGEST: usize = 180;

/// Which notifications the user wants. Reminders and scheduled tasks always show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertSettings {
    /// When a task that took a while is done.
    pub finished: bool,
    /// When Dendri waits for a yes.
    pub asks: bool,
    /// Seconds a task has to take before its end is worth a notification.
    pub long_task_secs: u64,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            finished: true,
            asks: true,
            long_task_secs: 20,
        }
    }
}

impl SettingsSection for AlertSettings {
    const KEY: &'static str = "alerts";
}

impl AlertSettings {
    /// Whether the end of a task that took `took` is worth a notification.
    pub fn tells_of(&self, took: Duration) -> bool {
        self.finished && took.as_secs() >= self.long_task_secs
    }
}

/// What the user pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertAnswer {
    /// The notification itself, to see more.
    Open,
    ReminderDone(u64),
    ReminderLater(u64),
    StartTask(u64),
    SkipTask(u64),
}

impl AlertAnswer {
    /// How it travels through the notification and back.
    fn code(self) -> String {
        match self {
            Self::Open => "open".to_owned(),
            Self::ReminderDone(id) => format!("reminder-done:{id}"),
            Self::ReminderLater(id) => format!("reminder-later:{id}"),
            Self::StartTask(id) => format!("start-task:{id}"),
            Self::SkipTask(id) => format!("skip-task:{id}"),
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        if code == "open" {
            return Some(Self::Open);
        }
        let (what, id) = code.split_once(':')?;
        let id = id.parse().ok()?;
        Some(match what {
            "reminder-done" => Self::ReminderDone(id),
            "reminder-later" => Self::ReminderLater(id),
            "start-task" => Self::StartTask(id),
            "skip-task" => Self::SkipTask(id),
            _ => return None,
        })
    }

    fn choice(self, label: &str) -> Choice {
        Choice {
            label: t(label).to_owned(),
            answer: self.code(),
        }
    }
}

/// Shows Dendri's notifications.
pub struct Alerts {
    notifications: Notifications,
}

impl Alerts {
    /// `folder` is where the zip copy keeps the picture Windows shows beside them.
    pub fn new(folder: &Path, notifier: Notifier) -> Self {
        let icon = folder.join("notification.png");
        let written = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&icon, ICON));
        if let Err(error) = written {
            tracing::warn!(%error, "notifications will show without Dendri's picture");
        }
        let on_answer = Arc::new(move |code: String| match AlertAnswer::from_code(&code) {
            Some(answer) => notifier.send(UiEvent::AlertAnswered(answer)),
            None => tracing::warn!(%code, "a notification came back with an unknown answer"),
        });
        Self {
            notifications: Notifications::new(&icon, on_answer),
        }
    }

    fn show(&self, title: &str, text: &str, stays: bool, choices: Vec<Choice>) {
        let shown = self.notifications.show(&Notification {
            title: title.to_owned(),
            text: shortened(text),
            answer: AlertAnswer::Open.code(),
            choices,
            stays,
        });
        // The same news is in the prompt bar, so a refusal is only worth the log.
        if let Err(error) = shown {
            tracing::info!(%error, "no notification was shown");
        }
    }

    pub fn finished(&self, worked: bool, words: &str) {
        let title = if worked {
            t("Dendri is done")
        } else {
            t("Dendri could not finish")
        };
        self.show(title, words, false, Vec::new());
    }

    pub fn asks(&self, question: &str) {
        self.show(t("Dendri needs your yes"), question, false, Vec::new());
    }

    pub fn reminder(&self, id: u64, text: &str) {
        self.show(
            t("Reminder"),
            text,
            true,
            vec![
                AlertAnswer::ReminderDone(id).choice("Done"),
                AlertAnswer::ReminderLater(id).choice("In 10 minutes"),
            ],
        );
    }

    pub fn time_for(&self, id: u64, task: &str) {
        self.show(
            t("Time for a task"),
            task,
            true,
            vec![
                AlertAnswer::StartTask(id).choice("Start"),
                AlertAnswer::SkipTask(id).choice("Not now"),
            ],
        );
    }
}

fn shortened(text: &str) -> String {
    let text = text.trim();
    let mut short: String = text.chars().take(LONGEST).collect();
    if short.len() < text.len() {
        short.push('\u{2026}');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_come_back_as_they_went() {
        for answer in [
            AlertAnswer::Open,
            AlertAnswer::ReminderDone(7),
            AlertAnswer::ReminderLater(7),
            AlertAnswer::StartTask(u64::MAX),
            AlertAnswer::SkipTask(0),
        ] {
            assert_eq!(AlertAnswer::from_code(&answer.code()), Some(answer));
        }
        for bad in ["", "close", "start-task:", "start-task:x", "other:1"] {
            assert_eq!(AlertAnswer::from_code(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_long_tasks_are_worth_a_notification() {
        let mut settings = AlertSettings::default();
        assert!(!settings.tells_of(Duration::from_secs(19)));
        assert!(settings.tells_of(Duration::from_secs(20)));
        settings.finished = false;
        assert!(!settings.tells_of(Duration::from_secs(600)));
    }

    #[test]
    fn long_words_are_cut() {
        assert_eq!(shortened("  done  "), "done");
        assert_eq!(shortened(&"a".repeat(500)).chars().count(), LONGEST + 1);
    }
}
