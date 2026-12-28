use dendri_core::{SettingsSection, Shade};
use dendri_desktop::speech::Recognizer;
use serde::{Deserialize, Serialize};

/// Slowest and fastest pace for Dendri's pointer, as a multiple of the normal pace.
pub const POINTER_SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.25..=4.0;

/// Colors of what Dendri draws over the screen; `None` follows the theme's accent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ink {
    /// Boxes, circles and arrows.
    pub line: Option<[u8; 3]>,
    /// Text of notes and labels.
    pub text: Option<[u8; 3]>,
    /// Background of notes and labels.
    pub background: Option<[u8; 3]>,
}

/// Which screen edge the mascot sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSide {
    Left,
    #[default]
    Right,
}

/// Which look Dendri's windows have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookChoice {
    #[default]
    Light,
    Dark,
    /// Whatever Windows uses for its apps.
    System,
}

impl LookChoice {
    /// The look to draw with, given the one the system uses, if it says.
    pub fn shade(self, system: Option<egui::Theme>) -> Shade {
        let dark = match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => system == Some(egui::Theme::Dark),
        };
        if dark {
            Shade::Dark
        } else {
            Shade::Light
        }
    }
}

/// Whether the welcome still has to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// Set for a new install, until the user closes the welcome.
    Pending,
    /// Also what settings from before the welcome existed mean.
    #[default]
    Done,
}

/**
    GPU backend eframe draws with. wgpu is the default: on Windows it presents
    through DirectComposition with per-pixel alpha, which the clear check in CI
    proves leaves nothing around the mascot. Glow (OpenGL) is the fallback for
    PCs where Direct3D 12 and Vulkan cannot start.
*/
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererChoice {
    Glow,
    #[default]
    Wgpu,
}

impl RendererChoice {
    const ALL: [Self; 2] = [Self::Glow, Self::Wgpu];

    /// The one to try when this one cannot start on this PC.
    pub fn other(self) -> Self {
        match self {
            Self::Glow => Self::Wgpu,
            Self::Wgpu => Self::Glow,
        }
    }

    /// The name used in settings and in the `DENDRI_RENDERER` override.
    pub fn name(self) -> &'static str {
        match self {
            Self::Glow => "glow",
            Self::Wgpu => "wgpu",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL
            .into_iter()
            .find(|choice| choice.name().eq_ignore_ascii_case(name))
    }
}

/// How the app's own windows look and behave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub setup: Setup,
    pub dock_side: DockSide,
    /// Mascot's vertical position as a fraction of the screen height.
    pub dock_y: f32,
    /// Mascot size in points.
    pub mascot_size: f32,
    /// Seconds without use before the mascot tucks into the edge. 0 keeps it out.
    pub peek_after_secs: f32,
    /// Shortcut that opens or closes the prompt bar, such as `Ctrl+Alt+Space`.
    pub summon_hotkey: String,
    /// Shortcut that stops whatever Dendri is doing.
    pub stop_hotkey: String,
    /// Shortcut that takes everything Dendri drew off the screen.
    pub clear_hotkey: String,
    /// Pressing Esc twice in quick succession stops a run and clears the drawings, from any app.
    pub escape_twice_stops: bool,
    /// Longest gap between the two Esc presses, in milliseconds.
    pub escape_twice_ms: u64,
    /// Shortcut held down to talk to Dendri; letting go ends listening.
    pub voice_hotkey: String,
    /// Shortcut that asks about the text selected in whatever app is in use.
    pub selection_hotkey: String,
    /// Sends what was said as soon as listening ends, instead of leaving it to edit.
    pub voice_sends: bool,
    /// Which recognizer turns what is said into words.
    pub voice_recognizer: Recognizer,
    /// Starts working at the first pause after a finished thought and hands it the rest as it comes.
    pub act_while_talking: bool,
    /** With `act_while_talking`, clicks and types as soon as it knows what to
    do, without waiting for the user to finish speaking. */
    pub act_before_quiet: bool,
    /** After a spoken request, keeps the conversation going without the key:
    Dendri listens for a stop, a new request or an answer while it works, and
    for the next words after it speaks. Only with Dendri's own recognizer,
    which never sends sound off the computer. */
    pub keep_listening: bool,
    /// Seconds Dendri waits for the next words after it speaks.
    pub keep_listening_secs: f32,
    /** Listens for `wake_phrase` without a shortcut. Off by default, because it
    keeps the microphone open and sends what follows the phrase to Windows'
    online speech recognition. */
    pub hands_free: bool,
    /// Words that start a hands-free session, such as "Hey Dendri".
    pub wake_phrase: String,
    /// Seconds of quiet that end a hands-free session.
    pub hands_free_pause_secs: f32,
    /// Draws Dendri's pointer, clicks and highlights over other apps while it works.
    pub show_pointer: bool,
    /// Shows the last picture of the screen Dendri took in the bubbles while it works.
    pub show_glimpse: bool,
    /// Seconds a box, circle, arrow or note Dendri draws stays on screen.
    pub highlight_secs: f32,
    /// Colors of what Dendri draws over the screen.
    pub ink: Ink,
    /** How fast Dendri's own pointer walks to where it acts: 1.0 is normal,
    lower is slower and easier to follow, higher is quicker. */
    pub pointer_speed: f32,
    pub renderer: RendererChoice,
    pub look: LookChoice,
    /// Code of the language everything is shown in, such as "fil".
    pub language: String,
    pub reduce_motion: bool,
    /** Folded parts of Settings the user opened or shut, by key: true is open.
    A part not listed starts the way its page sets. */
    pub folds: std::collections::BTreeMap<String, bool>,
    /// Width of the prompt bar in points.
    pub prompt_width: f32,
    /// Last screen size seen, so the mascot starts in the right spot before the first frame.
    pub last_screen: [f32; 2],
}

/// Shortest and longest wait for the next words after Dendri speaks, in seconds.
pub const KEEP_LISTENING_RANGE: std::ops::RangeInclusive<f32> = 2.0..=20.0;

/// Shortest and longest pause that may end a hands-free session, in seconds.
pub const HANDS_FREE_PAUSE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=6.0;

impl UiSettings {
    /// The phrase the wake watch listens for, or nothing while hands-free is off.
    pub fn listening_for(&self) -> Option<&str> {
        self.hands_free.then_some(self.wake_phrase.as_str())
    }

    /// How long a pause ends a hands-free session.
    pub fn hands_free_pause(&self) -> std::time::Duration {
        let secs = self.hands_free_pause_secs.clamp(
            *HANDS_FREE_PAUSE_RANGE.start(),
            *HANDS_FREE_PAUSE_RANGE.end(),
        );
        std::time::Duration::from_secs_f32(secs)
    }

    /// How long Dendri waits for the next words after it speaks.
    pub fn keep_listening_wait(&self) -> std::time::Duration {
        let secs = self
            .keep_listening_secs
            .clamp(*KEEP_LISTENING_RANGE.start(), *KEEP_LISTENING_RANGE.end());
        std::time::Duration::from_secs_f32(secs)
    }

    /// Every way to stop a run, in words, such as "Esc twice or Ctrl+Alt+Escape".
    pub fn stop_keys(&self) -> String {
        if self.escape_twice_stops {
            dendri_core::tr!("Esc twice or {}", self.stop_hotkey)
        } else {
            self.stop_hotkey.clone()
        }
    }
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            setup: Setup::default(),
            dock_side: DockSide::Right,
            dock_y: 0.62,
            mascot_size: 84.0,
            peek_after_secs: 8.0,
            summon_hotkey: "Ctrl+Alt+Space".into(),
            stop_hotkey: "Ctrl+Alt+Escape".into(),
            clear_hotkey: "Ctrl+Alt+Backspace".into(),
            escape_twice_stops: true,
            escape_twice_ms: 450,
            voice_hotkey: "Ctrl+Alt+V".into(),
            selection_hotkey: "Ctrl+Alt+A".into(),
            voice_sends: true,
            voice_recognizer: Recognizer::Dendri,
            act_while_talking: true,
            act_before_quiet: true,
            hands_free: false,
            wake_phrase: "Hey Dendri".into(),
            hands_free_pause_secs: 2.0,
            keep_listening: true,
            keep_listening_secs: 6.0,
            show_pointer: true,
            show_glimpse: false,
            highlight_secs: 8.0,
            ink: Ink::default(),
            pointer_speed: 1.0,
            renderer: RendererChoice::Wgpu,
            look: LookChoice::default(),
            language: dendri_core::i18n::ENGLISH.to_owned(),
            reduce_motion: false,
            folds: std::collections::BTreeMap::new(),
            prompt_width: 560.0,
            last_screen: [1920.0, 1080.0],
        }
    }
}

impl SettingsSection for UiSettings {
    const KEY: &'static str = "ui";
}

impl UiSettings {
    /// Size of the mascot's window, with room for its glow and rings.
    pub fn dock_window(&self) -> f32 {
        self.mascot_size.clamp(48.0, 160.0) * 1.3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_names_match_settings_and_fall_back_to_each_other() {
        for choice in RendererChoice::ALL {
            let stored = toml::Value::try_from(choice).expect("renderer encodes");
            assert_eq!(stored.as_str(), Some(choice.name()));
            assert_eq!(RendererChoice::from_name(choice.name()), Some(choice));
            assert_ne!(choice.other(), choice);
            assert_eq!(choice.other().other(), choice);
        }
        assert_eq!(
            RendererChoice::from_name(" WGPU "),
            Some(RendererChoice::Wgpu)
        );
        assert_eq!(RendererChoice::from_name("vulkan"), None);
        assert_eq!(RendererChoice::from_name(""), None);
    }

    #[test]
    fn defaults_round_trip_through_toml() {
        let settings = UiSettings::default();
        let text = toml::to_string(&settings).unwrap();
        let parsed: UiSettings = toml::from_str(&text).unwrap();
        assert_eq!(parsed, settings);
    }

    #[test]
    fn partial_section_keeps_other_defaults() {
        let parsed: UiSettings = toml::from_str("dock_side = \"left\"\n").unwrap();
        assert_eq!(parsed.dock_side, DockSide::Left);
        assert_eq!(parsed.stop_hotkey, UiSettings::default().stop_hotkey);
    }

    #[test]
    fn hands_free_is_off_until_turned_on() {
        let mut settings = UiSettings::default();
        assert_eq!(settings.listening_for(), None);
        settings.hands_free = true;
        assert_eq!(settings.listening_for(), Some("Hey Dendri"));
        settings.hands_free_pause_secs = 0.0;
        assert_eq!(
            settings.hands_free_pause(),
            std::time::Duration::from_secs_f32(*HANDS_FREE_PAUSE_RANGE.start())
        );
    }
}
