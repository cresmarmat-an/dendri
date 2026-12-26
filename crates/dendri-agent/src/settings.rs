use std::collections::BTreeMap;

use dendri_core::SettingsSection;
use dendri_desktop::ImageFormat;
use serde::{Deserialize, Serialize};

/// Which model Dendri talks to, and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Model servers running on this computer, which need no key or account.
    pub local_servers: Vec<LocalServer>,
    /// Any other command-line program the user set up as a provider.
    pub custom_clis: Vec<CustomCli>,
    /** Sends the running conversation with each request, so "it" and "that"
    make sense. It lasts until the user starts fresh in Settings. */
    pub remember_conversation: bool,
    /// How long the model thinks before each step.
    pub thinking: Thinking,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            provider: String::new(),
            model: String::new(),
            custom_instructions: String::new(),
            cli_paths: BTreeMap::new(),
            byok: Vec::new(),
            local_servers: vec![
                LocalServer {
                    id: "ollama".into(),
                    name: "Ollama".into(),
                    base_url: "http://localhost:11434/v1".into(),
                    install_page: "https://ollama.com/download".into(),
                    start_hint:
                        "Start Ollama, then download a model, such as with `ollama pull qwen3`."
                            .into(),
                },
                LocalServer {
                    id: "lmstudio".into(),
                    name: "LM Studio".into(),
                    base_url: "http://localhost:1234/v1".into(),
                    install_page: "https://lmstudio.ai/download".into(),
                    start_hint: "Open LM Studio, load a model and turn on its local server.".into(),
                },
            ],
            custom_clis: Vec::new(),
            remember_conversation: true,
            thinking: Thinking::default(),
        }
    }
}

/** A command-line program the user set up as a provider. The request goes in
on stdin and the reply comes back on stdout. In `args`, `{model}` becomes the
chosen model and `{mcp_config}` the path of an MCP config naming Dendri's
tools, for programs that take one, so they can use the computer. */
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomCli {
    /// Stable id, used in the provider id.
    pub id: String,
    pub name: String,
    /// The program, by name on PATH or by full path.
    pub program: String,
    pub args: Vec<String>,
    /// Model names typed in by the user; used when `models_args` is empty.
    pub models: Vec<String>,
    /// Arguments that make the program print its models, one per line.
    pub models_args: Vec<String>,
    pub output: CliOutput,
}

/// How a custom program writes its reply.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum CliOutput {
    /// Everything on stdout is the reply.
    #[default]
    Text,
    /** One JSON object per line; the text at `text_pointer`, a JSON pointer
    such as `/item/text`, is each piece of the reply. */
    JsonLines { text_pointer: String },
}

impl SettingsSection for AgentSettings {
    const KEY: &'static str = "agent";
}

/** How long the model thinks before each step. Every step of a task is one
turn of the model, so less thinking per turn makes the whole task faster;
desktop steps such as opening an app or clicking a button need little. */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Thinking {
    /// The least thinking the program allows for: fastest.
    #[default]
    Quick,
    Balanced,
    /// Whatever the program itself is set to, often its most thorough.
    Thorough,
}

impl Thinking {
    /** The effort level the CLIs take (`--effort` for Claude Code and
    Antigravity, `model_reasoning_effort` for Codex), or none to leave the
    program's own setting. */
    pub fn effort(self) -> Option<&'static str> {
        match self {
            Self::Quick => Some("low"),
            Self::Balanced => Some("medium"),
            Self::Thorough => None,
        }
    }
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
    /// The preset it was made from, from `provider_presets.toml`; empty for a custom one.
    #[serde(default)]
    pub preset: String,
    /// Extra headers sent with every request, by name.
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    /** Model names typed in by the user. When there are any they are the list,
    for APIs that have no model list of their own. */
    #[serde(default)]
    pub models: Vec<String>,
}

/** A model server on this computer that speaks the OpenAI-compatible API,
such as Ollama or LM Studio. Its models come from the server's own list. */
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalServer {
    /// Stable id, used in the provider id.
    pub id: String,
    pub name: String,
    /// Where its OpenAI-compatible API answers, ending in `/v1`.
    pub base_url: String,
    /// The official download page, offered when it is not running.
    pub install_page: String,
    /// What to do when it is installed but not answering.
    pub start_hint: String,
}

/// The user's own rule for one kind of action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRule {
    /// Dendri may do it; the control mode decides whether it asks.
    #[default]
    Allow,
    /// Dendri always asks first, whatever the control mode.
    Ask,
    /// Dendri never does it.
    Block,
}

impl ControlSettings {
    /// The user's rule for `tool`, allowed when they set none.
    pub fn rule_for(&self, tool: &str) -> ActionRule {
        self.action_rules.get(tool).copied().unwrap_or_default()
    }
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
    /** How far the user moves their mouse, in pixels, before it counts as taking
    over: while Dendri borrows the real pointer it hands it back and stops the
    run. 0 turns this off. */
    pub take_back_distance: u32,
    /** Moving the mouse further than `take_back_distance` while Dendri works
    stops it at once, so the user can take over just by reaching for it. */
    pub stop_on_mouse: bool,
    /** Dendri does not look at private browser windows or password managers,
    and never types into a password box. */
    pub privacy_shield: bool,
    /** The user's own rule for a tool, by tool name. A tool without one is
    allowed, and then `mode` decides whether Dendri asks. */
    pub action_rules: BTreeMap<String, ActionRule>,
    /** Tells the model, and the user, when text Dendri read looks like orders
    aimed at an AI, so a page cannot steer it. */
    pub warn_on_planted_orders: bool,
    /// After every click, keystroke or drag, take a fresh look and hand it back with the result.
    pub look_after_action: bool,
    /** Longest wait for the screen to hold still before that look, in
    milliseconds. Dendri looks as soon as it settles, so most looks come sooner. */
    pub settle_ms: u32,
    /** After an action, send the model only the part of the screen that changed
    when that is a small part, which is faster and uses less of the plan. */
    pub send_changes_only: bool,
    /// Longest side of the live view shown beside Dendri, in pixels.
    pub live_view_edge: u32,
    /** Most controls of the window in use listed with each screenshot, for
    the model to act on exactly by number. 0 lists none. */
    pub controls_listed: usize,
    /// Most characters of a command's output handed back to the model.
    pub command_output_chars: u32,
    /// Screenshots show Dendri's own windows too, instead of what is behind them.
    pub include_own_ui_in_screenshots: bool,
    /// Where nothing else reaches an app, Dendri may use the real pointer for a moment and put it back.
    pub borrow_real_pointer: bool,
    /// Window classes or program names that take only real mouse input, such as games.
    pub real_input_apps: Vec<String>,
    /** More window classes or program names that ignore posted mouse
    messages, beyond `AUTOMATION_ONLY_APPS`; Dendri tries UI Automation, then
    the real pointer. */
    pub automation_only_apps: Vec<String>,
    /** Longest an action waits for Dendri's pointer to walk to its spot and press,
    in milliseconds. After that it goes ahead anyway. */
    pub pointer_wait_ms: u32,
    /// How long Dendri waits for one app to answer UI Automation, in milliseconds.
    pub automation_timeout_ms: u32,
}

/** Window classes that ignore mouse messages posted to them, so Dendri goes
from UI Automation straight to the real pointer instead of posting a click
that does nothing and costs the model a step to notice: Store and WinUI
apps, the Start menu, Chromium browsers and Electron apps (Chrome, Edge and
the like), and File Explorer's file views. These always apply, whatever the
settings file lists. */
pub const AUTOMATION_ONLY_APPS: &[&str] = &[
    "Windows.UI.Core.CoreWindow",
    "ApplicationFrameInputSinkWindow",
    "Microsoft.UI.Content.DesktopChildSiteBridge",
    "Windows.UI.Input.InputSite.WindowClass",
    "Windows.UI.Composition.DesktopWindowContentBridge",
    "DesktopWindowXamlSource",
    "Chrome_RenderWidgetHostHWND",
    "Chrome_WidgetWin_1",
    "DirectUIHWND",
];

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            mode: ControlMode::Autonomous,
            screenshot_max_edge: 1568,
            image_format: ImageFormat::Jpeg,
            jpeg_quality: 80,
            glide_pointer: true,
            take_back_distance: 24,
            stop_on_mouse: true,
            privacy_shield: true,
            action_rules: BTreeMap::new(),
            warn_on_planted_orders: true,
            look_after_action: true,
            settle_ms: 1_500,
            send_changes_only: true,
            live_view_edge: 360,
            controls_listed: 150,
            command_output_chars: 12_000,
            include_own_ui_in_screenshots: false,
            borrow_real_pointer: true,
            real_input_apps: names(&[
                "UnityWndClass",
                "UnrealWindow",
                "SDL_app",
                "GLFW30",
                "Valve001",
                "CryENGINE",
                "LWJGL",
                "YYGameMakerYY",
            ]),
            automation_only_apps: Vec::new(),
            pointer_wait_ms: 2500,
            automation_timeout_ms: 2000,
        }
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

impl SettingsSection for ControlSettings {
    const KEY: &'static str = "control";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_act_freely() {
        let control = ControlSettings::default();
        assert_eq!(control.mode, ControlMode::Autonomous);
        assert!(!control.include_own_ui_in_screenshots);
        assert!(control.borrow_real_pointer);
        assert!(!control.real_input_apps.is_empty());
    }

    #[test]
    fn settings_saved_with_removed_switches_and_limits_still_load() {
        let parsed: ControlSettings =
            toml::from_str("mode = \"autonomous\"\nask_before_commands = true\nmax_steps = 80\ncommand_timeout_secs = 120").unwrap();
        assert_eq!(parsed.mode, ControlMode::Autonomous);
    }

    #[test]
    fn partial_sections_fill_in_defaults() {
        let parsed: ControlSettings = toml::from_str("mode = \"ask\"").unwrap();
        assert_eq!(parsed.mode, ControlMode::Ask);
        assert_eq!(parsed.settle_ms, ControlSettings::default().settle_ms);
    }
}
