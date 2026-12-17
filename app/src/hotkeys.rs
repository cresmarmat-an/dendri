use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::events::{Notifier, UiEvent};

/// What a global shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Summon,
    Stop,
    /// Held to talk: pressing starts listening, letting go ends it.
    Voice,
}

/// System-wide shortcuts, registered with the OS so they work from any app.
pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    bound: Vec<(HotKey, HotkeyAction)>,
    /// Problems to show in settings, such as a shortcut another app already owns.
    pub problems: Vec<String>,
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
                problems: vec![format!("Global shortcuts are unavailable: {error}")],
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
            match parse(text) {
                Ok(hotkey) => match manager.register(hotkey) {
                    Ok(()) => self.bound.push((hotkey, *action)),
                    Err(error) => self
                        .problems
                        .push(format!("{text} could not be registered: {error}")),
                },
                Err(problem) => self.problems.push(problem),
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

/// Parses a shortcut such as `Ctrl+Alt+Space`, with a readable error.
pub fn parse(text: &str) -> Result<HotKey, String> {
    text.trim()
        .parse::<HotKey>()
        .map_err(|error| format!("\"{text}\" is not a shortcut: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_parse() {
        let defaults = crate::ui_settings::UiSettings::default();
        assert!(parse(&defaults.summon_hotkey).is_ok());
        assert!(parse(&defaults.stop_hotkey).is_ok());
        assert!(parse(&defaults.voice_hotkey).is_ok());
    }

    #[test]
    fn nonsense_is_rejected() {
        assert!(parse("Ctrl+").is_err());
        assert!(parse("Banana+Q").is_err());
    }
}
