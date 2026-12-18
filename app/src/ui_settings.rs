use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

/// Which screen edge the mascot sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockSide {
    Left,
    #[default]
    Right,
}

/**
    GPU backend eframe draws with. Glow is the default because it handles
    transparent windows on every Windows driver; wgpu uses Direct3D 12 or Vulkan.
*/
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererChoice {
    #[default]
    Glow,
    Wgpu,
}

/// How the app's own windows look and behave.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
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
    /// Pressing Esc twice in quick succession stops a run, from any app.
    pub escape_twice_stops: bool,
    /// Longest gap between the two Esc presses, in milliseconds.
    pub escape_twice_ms: u64,
    /// Shortcut held down to talk to Dendri; letting go ends listening.
    pub voice_hotkey: String,
    /// Sends what was said as soon as listening ends, instead of leaving it to edit.
    pub voice_sends: bool,
    /// Starts working at the first pause while talking and hands it the rest as it comes.
    pub act_while_talking: bool,
    /// Draws Dendri's pointer, clicks and highlights over other apps while it works.
    pub show_pointer: bool,
    /// Seconds a box Dendri draws around something stays on screen.
    pub highlight_secs: f32,
    pub renderer: RendererChoice,
    pub reduce_motion: bool,
    /// Width of the prompt bar in points.
    pub prompt_width: f32,
    /// Last screen size seen, so the mascot starts in the right spot before the first frame.
    pub last_screen: [f32; 2],
}

impl UiSettings {
    /// Every way to stop a run, in words, such as "Esc twice or Ctrl+Alt+Escape".
    pub fn stop_keys(&self) -> String {
        if self.escape_twice_stops {
            format!("Esc twice or {}", self.stop_hotkey)
        } else {
            self.stop_hotkey.clone()
        }
    }
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            dock_side: DockSide::Right,
            dock_y: 0.62,
            mascot_size: 84.0,
            peek_after_secs: 8.0,
            summon_hotkey: "Ctrl+Alt+Space".into(),
            stop_hotkey: "Ctrl+Alt+Escape".into(),
            escape_twice_stops: true,
            escape_twice_ms: 450,
            voice_hotkey: "Ctrl+Alt+V".into(),
            voice_sends: true,
            act_while_talking: true,
            show_pointer: true,
            highlight_secs: 8.0,
            renderer: RendererChoice::Glow,
            reduce_motion: false,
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
}
