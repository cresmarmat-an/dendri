use std::collections::BTreeMap;

use dendri_core::SettingsSection;
use dendri_desktop::ImageFormat;
use serde::{Deserialize, Serialize};

/// Which model Dendri talks to, and how.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    /// Provider id, such as `claude-cli` or `byok:<profile id>`. Empty means none picked yet.
    pub provider: String,
    /// Model id as the provider reported it.
    pub model: String,
    /// Extra instructions appended to Dendri's system prompt.
    pub custom_instructions: String,
    /// Full paths for CLIs that are not on PATH, by provider id.
    pub cli_paths: BTreeMap<String, String>,
    /// Your own API endpoints. Keys live in the system's credential store, not here.
    pub byok: Vec<ByokProfile>,
}

impl SettingsSection for AgentSettings {
    const KEY: &'static str = "agent";
}

/// One bring-your-own-key endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByokProfile {
    /// Stable id, used for the stored key and the provider id.
    pub id: String,
    /// Name shown in the model picker.
    pub name: String,
    /// API format id from the `api_formats` catalog.
    pub format: String,
    /// Base URL of the API. Empty uses the format's default.
    pub base_url: String,
}

/// Whether Dendri asks before each action on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    /// Ask before every click, keystroke or drag.
    Ask,
    /// Act without asking. A banner shows while it drives, and the stop shortcut ends it.
    #[default]
    Autonomous,
}

/// How the agent sees and drives the computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlSettings {
    pub mode: ControlMode,
    /// Longest side of the screenshot sent to the model, in pixels.
    pub screenshot_max_edge: u32,
    pub image_format: ImageFormat,
    pub jpeg_quality: u8,
    /// Glide the pointer instead of jumping, so hover effects fire.
    pub glide_pointer: bool,
    /// Moving the mouse this many pixels away from where Dendri left it stops the run. 0 turns this off.
    pub take_back_distance: u32,
    /// Most tool calls in one request before Dendri stops.
    pub max_steps: u32,
    /// After every click, keystroke or drag, take a fresh look and hand it back with the result.
    pub look_after_action: bool,
    /// How long the screen gets to settle before that look, in milliseconds.
    pub settle_ms: u32,
    /// Longest side of the live view shown beside Dendri, in pixels.
    pub live_view_edge: u32,
    /// Terminal commands wait for a yes even when Dendri acts without asking.
    pub ask_before_commands: bool,
    /// A terminal command is stopped after this many seconds.
    pub command_timeout_secs: u32,
    /// Most characters of a command's output handed back to the model.
    pub command_output_chars: u32,
    /// Screenshots show Dendri's own windows too, instead of what is behind them.
    pub include_own_ui_in_screenshots: bool,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            mode: ControlMode::Autonomous,
            screenshot_max_edge: 1568,
            image_format: ImageFormat::Jpeg,
            jpeg_quality: 80,
            glide_pointer: true,
            take_back_distance: 24,
            max_steps: 80,
            look_after_action: true,
            settle_ms: 400,
            live_view_edge: 360,
            ask_before_commands: true,
            command_timeout_secs: 120,
            command_output_chars: 12_000,
            include_own_ui_in_screenshots: false,
        }
    }
}

impl ControlSettings {
    /// The stored name of `ask_before_commands`; settings saved without it predate the switch.
    pub const COMMAND_SWITCH: &'static str = "ask_before_commands";
}

impl SettingsSection for ControlSettings {
    const KEY: &'static str = "control";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_act_freely_but_ask_before_commands() {
        let control = ControlSettings::default();
        assert_eq!(control.mode, ControlMode::Autonomous);
        assert!(control.ask_before_commands);
        assert!(!control.include_own_ui_in_screenshots);
    }

    #[test]
    fn the_command_switch_is_stored_under_its_name() {
        let stored = toml::Value::try_from(ControlSettings::default()).unwrap();
        assert_eq!(
            stored.get(ControlSettings::COMMAND_SWITCH),
            Some(&toml::Value::Boolean(true))
        );
    }

    #[test]
    fn partial_sections_fill_in_defaults() {
        let parsed: ControlSettings = toml::from_str("mode = \"ask\"").unwrap();
        assert_eq!(parsed.mode, ControlMode::Ask);
        assert_eq!(parsed.max_steps, ControlSettings::default().max_steps);
    }
}
