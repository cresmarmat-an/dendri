use dendri_core::tr;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{Error as HotkeyError, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::events::{Notifier, UiEvent};
use crate::ui_settings::UiSettings;

/// What a global shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Summon,
    Stop,
    /// Takes everything drawn off the screen, whatever else is going on.
    Clear,
    /// Held to talk: pressing starts listening, letting go ends it.
    Voice,
    /// Asks about the text selected in whatever app is in use.
    Selection,
}

impl HotkeyAction {
    /// Every action, in the order Settings lists them.
    pub const ALL: [Self; 5] = [
        Self::Summon,
        Self::Stop,
        Self::Clear,
        Self::Voice,
        Self::Selection,
    ];

    /// The setting that holds its shortcut.
    pub fn combo(self, settings: &UiSettings) -> &str {
        match self {
            Self::Summon => &settings.summon_hotkey,
            Self::Stop => &settings.stop_hotkey,
            Self::Clear => &settings.clear_hotkey,
            Self::Voice => &settings.voice_hotkey,
            Self::Selection => &settings.selection_hotkey,
        }
    }

    pub fn set_combo(self, settings: &mut UiSettings, combo: String) {
        *match self {
            Self::Summon => &mut settings.summon_hotkey,
            Self::Stop => &mut settings.stop_hotkey,
            Self::Clear => &mut settings.clear_hotkey,
            Self::Voice => &mut settings.voice_hotkey,
            Self::Selection => &mut settings.selection_hotkey,
        } = combo;
    }

    /// Its name and explanation in Settings.
    pub fn row(self) -> (&'static str, &'static str) {
        match self {
            Self::Summon => ("Open the prompt bar", ""),
            Self::Stop => (
                "Stop Dendri",
                "Ends the current task, even while Dendri is clicking, and clears what it drew.",
            ),
            Self::Clear => (
                "Clear the drawings",
                "Takes everything drawn on the screen away, yours too, and lets Dendri carry on.",
            ),
            Self::Voice => (
                "Talk to Dendri",
                "Hold it down and speak; let go to finish.",
            ),
            Self::Selection => (
                "Ask about selected text",
                "Select text in any app and press it, then say what to do with the text.",
            ),
        }
    }

    /// Shortcuts offered in turn when the chosen one is taken.
    fn alternatives(self) -> &'static [&'static str] {
        match self {
            Self::Summon => &[
                "Ctrl+Alt+D",
                "Ctrl+Shift+Space",
                "Alt+Shift+D",
                "Ctrl+Alt+F9",
            ],
            Self::Stop => &["Ctrl+Alt+End", "Ctrl+Alt+Pause", "Ctrl+Alt+F10"],
            Self::Clear => &[
                "Ctrl+Shift+Alt+Backspace",
                "Ctrl+Alt+F11",
                "Ctrl+Shift+Alt+E",
            ],
            Self::Voice => &["Ctrl+Alt+M", "Ctrl+Shift+Alt+V", "Ctrl+Alt+F8"],
            Self::Selection => &["Ctrl+Alt+Q", "Ctrl+Shift+Alt+A", "Ctrl+Alt+F7"],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Summon => "Open Dendri",
            Self::Stop => "Stop",
            Self::Clear => "Clear the drawings",
            Self::Voice => "Talk",
            Self::Selection => "Ask about selected text",
        }
    }
}

/// A shortcut that could not be set up, and a free one to use instead when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyProblem {
    pub action: Option<HotkeyAction>,
    pub message: String,
    /// A shortcut that was free a moment ago, ready for a one-click switch.
    pub free_instead: Option<String>,
}

/// System-wide shortcuts, registered with the OS so they work from any app.
pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    bound: Vec<(HotKey, HotkeyAction)>,
    /// Problems to show in settings, such as a shortcut another app already owns.
    pub problems: Vec<HotkeyProblem>,
}

impl Hotkeys {
    /// Creates the manager and routes presses to the UI. Must run on the UI thread.
    pub fn new(notifier: Notifier) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            notifier.send(UiEvent::Hotkey {
                id: event.id(),
                pressed: event.state() == HotKeyState::Pressed,
            });
        }));
        match GlobalHotKeyManager::new() {
            Ok(manager) => Self {
                manager: Some(manager),
                bound: Vec::new(),
                problems: Vec::new(),
            },
            Err(error) => Self {
                manager: None,
                bound: Vec::new(),
                problems: vec![HotkeyProblem {
                    action: None,
                    message: tr!(
                        "Shortcuts that work from any app are unavailable: {}",
                        error
                    ),
                    free_instead: None,
                }],
            },
        }
    }

    /// Replaces the registered shortcuts.
    pub fn apply(&mut self, shortcuts: &[(&str, HotkeyAction)]) {
        let Some(manager) = &self.manager else {
            return;
        };
        for (hotkey, _) in self.bound.drain(..) {
            if let Err(error) = manager.unregister(hotkey) {
                tracing::warn!(%error, "could not release a shortcut");
            }
        }
        self.problems.clear();
        for (text, action) in shortcuts {
            let hotkey = match parse(text) {
                Ok(hotkey) => hotkey,
                Err(message) => {
                    self.problems.push(HotkeyProblem {
                        action: Some(*action),
                        message,
                        free_instead: None,
                    });
                    continue;
                }
            };
            match manager.register(hotkey) {
                Ok(()) => self.bound.push((hotkey, *action)),
                Err(error) => {
                    tracing::warn!(shortcut = %text, %error, "could not register a shortcut");
                    let taken: Vec<&str> = shortcuts.iter().map(|(text, _)| *text).collect();
                    self.problems.push(HotkeyProblem {
                        action: Some(*action),
                        message: refusal(text.trim(), *action, &error),
                        free_instead: free_alternative(manager, *action, &taken),
                    });
                }
            }
        }
    }

    pub fn action(&self, id: u32) -> Option<HotkeyAction> {
        self.bound
            .iter()
            .find(|(hotkey, _)| hotkey.id() == id)
            .map(|(_, action)| *action)
    }
}

fn refusal(text: &str, action: HotkeyAction, error: &HotkeyError) -> String {
    let name = action.name();
    match error {
        HotkeyError::AlreadyRegistered(_) | HotkeyError::FailedToRegister(_) => tr!("{} for {} is already used by another app, or by another copy of Dendri that is still running. Pick another shortcut.", text, name),
        other => tr!("{} for {} could not be set up: {}", text, name, other),
    }
}

/// The first alternative that the system accepts right now and no other action uses.
fn free_alternative(
    manager: &GlobalHotKeyManager,
    action: HotkeyAction,
    taken: &[&str],
) -> Option<String> {
    action
        .alternatives()
        .iter()
        .filter(|candidate| {
            !taken
                .iter()
                .any(|used| used.trim().eq_ignore_ascii_case(candidate))
        })
        .find_map(|candidate| {
            let hotkey = parse(candidate).ok()?;
            manager.register(hotkey).ok()?;
            if let Err(error) = manager.unregister(hotkey) {
                tracing::warn!(%error, "could not release a shortcut that was only tried");
            }
            Some((*candidate).to_owned())
        })
}

/// Parses a shortcut such as `Ctrl+Alt+Space`, with a readable error.
pub fn parse(text: &str) -> Result<HotKey, String> {
    text.trim()
        .parse::<HotKey>()
        .map_err(|error| tr!("\"{}\" is not a shortcut: {}", text, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_parse() {
        let defaults = UiSettings::default();
        for action in HotkeyAction::ALL {
            assert!(parse(action.combo(&defaults)).is_ok(), "{action:?}");
        }
    }

    #[test]
    fn each_action_changes_only_its_own_shortcut() {
        for action in HotkeyAction::ALL {
            let mut settings = UiSettings::default();
            action.set_combo(&mut settings, "Ctrl+Alt+F1".into());
            for other in HotkeyAction::ALL {
                assert_eq!(other.combo(&settings) == "Ctrl+Alt+F1", other == action);
            }
        }
    }

    #[test]
    fn every_alternative_parses_and_differs_from_the_defaults() {
        let defaults = UiSettings::default();
        let used = HotkeyAction::ALL.map(|action| action.combo(&defaults).to_owned());
        for action in HotkeyAction::ALL {
            for candidate in action.alternatives() {
                assert!(parse(candidate).is_ok(), "{candidate}");
                assert!(!used.iter().any(|text| text == candidate), "{candidate}");
            }
        }
    }

    #[test]
    fn nonsense_is_rejected() {
        assert!(parse("Ctrl+").is_err());
        assert!(parse("Banana+Q").is_err());
    }
}
