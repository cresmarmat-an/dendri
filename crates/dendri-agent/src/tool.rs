use std::sync::Arc;

use dendri_desktop::{Desktop, Screenshot};
use serde_json::{json, Value};

use crate::mark::Locate;
use crate::memory::Memory;
use crate::provider::Glimpse;
use crate::settings::{ControlMode, ControlSettings};
use crate::AgentError;

/// Argument every acting tool takes: the model's reason, shown to the user live.
pub const INTENT: &str = "intent";

/// Whether a tool only looks or changes something on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads state; never needs permission.
    Observe,
    /// Moves the pointer, clicks or types; asks first unless control mode is autonomous.
    Act,
    /// Runs a terminal command; asks first while the user wants that, in any control mode.
    Command,
    /// Changes only Dendri's own notes on this computer; never needs permission.
    Local,
    /// Draws on Dendri's own layer for the user to see; changes nothing else and never needs permission.
    Show,
}

impl ToolKind {
    /// Acting tools and commands change the computer, so they wait for the user to stop talking and explain themselves.
    pub fn changes_things(self) -> bool {
        matches!(self, Self::Act | Self::Command)
    }

    /// Whether a call of this kind needs the user's yes under `control`.
    pub fn needs_yes(self, control: &ControlSettings) -> bool {
        match self {
            Self::Act => control.mode == ControlMode::Ask,
            Self::Command => control.mode == ControlMode::Ask || control.ask_before_commands,
            Self::Observe | Self::Local | Self::Show => false,
        }
    }
}

/// What a tool hands back to the model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutput {
    pub text: String,
    /// Encoded image and its MIME type.
    pub image: Option<(Vec<u8>, &'static str)>,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            image: None,
        }
    }
}

/// State shared by tool calls during a run. Lives on the executor's thread.
pub struct ToolContext {
    pub desktop: Desktop,
    pub control: ControlSettings,
    /// The last screenshot, used to map its coordinates back to the screen.
    pub last_screenshot: Option<Screenshot>,
    /// Where Dendri last left the pointer, to notice the user taking it back.
    pub pointer_left_at: Option<(i32, i32)>,
    /// A small copy of the last look, waiting to be shown in the live view.
    pub glimpse: Option<Glimpse>,
    /// What Dendri has learned about the user, for the `remember` tool.
    pub memory: Memory,
}

impl ToolContext {
    /**
        Maps screenshot coordinates to the screen. Without a screenshot yet the
        numbers are treated as screen pixels.
    */
    pub fn to_screen(&self, x: f64, y: f64) -> (i32, i32) {
        match &self.last_screenshot {
            Some(shot) => shot.to_screen(x as f32, y as f32),
            None => (x.round() as i32, y.round() as i32),
        }
    }

    /**
        Captures the display under the pointer (or `display`), remembers it for
        coordinate mapping and the live view, and returns it for the model.
    */
    pub fn look(&mut self, display: Option<usize>) -> Result<ToolOutput, AgentError> {
        let pointer = self.desktop.pointer()?;
        let shot = dendri_desktop::capture(display, pointer, self.control.screenshot_max_edge)?;
        let format = self.control.image_format;
        let bytes = shot.encode(format, self.control.jpeg_quality)?;
        let mut text = format!(
            "Screenshot of display {} ({}), {}x{} pixels.",
            shot.display.index,
            shot.display.name,
            shot.image.width(),
            shot.image.height()
        );
        if let Some((x, y)) = shot.from_screen(pointer.0, pointer.1) {
            text.push_str(&format!(
                " The pointer is at ({}, {}).",
                x.round(),
                y.round()
            ));
        }
        self.glimpse = Some(glimpse(&shot, self.control.live_view_edge));
        self.last_screenshot = Some(shot);
        Ok(ToolOutput {
            text,
            image: Some((bytes, format.mime())),
        })
    }

    /// Moves the pointer the way the user configured.
    pub fn move_pointer(&mut self, x: i32, y: i32) -> Result<(), AgentError> {
        let glide = self.control.glide_pointer;
        self.desktop.move_to(x, y, glide)?;
        Ok(())
    }
}

/// Shrinks a screenshot for the live view, keeping its shape.
fn glimpse(shot: &Screenshot, edge: u32) -> Glimpse {
    let (width, height) = shot.image.dimensions();
    let longest = width.max(height).max(1);
    let scale = (edge.max(1) as f32 / longest as f32).min(1.0);
    let small_width = ((width as f32 * scale).round() as u32).max(1);
    let small_height = ((height as f32 * scale).round() as u32).max(1);
    let small = image::imageops::thumbnail(&shot.image, small_width, small_height);
    Glimpse {
        width: small.width(),
        height: small.height(),
        rgba: Arc::from(small.into_raw()),
    }
}

/// One tool the model can call. Each lives in its own file under `tools/`.
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
    /// JSON Schema of the arguments.
    pub schema: fn() -> Value,
    /// One line for permission prompts and the activity list.
    pub summarize: fn(&Value) -> String,
    /// Where the call lands on screen, shown to the user before and while it runs.
    pub mark: Option<Locate>,
    pub run: fn(&mut ToolContext, &Value) -> Result<ToolOutput, AgentError>,
}

impl ToolSpec {
    /** The arguments schema the model sees. Acting tools also take an `intent`,
    so the user can follow along in Dendri's own words. */
    pub fn input_schema(&self) -> Value {
        let mut schema = (self.schema)();
        if !self.kind.changes_things() {
            return schema;
        }
        if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            properties.insert(
                INTENT.to_owned(),
                json!({
                    "type": "string",
                    "description": "What you are doing and why, in a few plain words the user reads live, such as \"Opening the Start menu to find Notepad\"."
                }),
            );
        }
        schema
    }
}

/// The model's reason for a call, when it gave one.
pub fn intent(args: &Value) -> Option<String> {
    args.get(INTENT)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Reads a required number argument.
pub fn number(tool: &str, args: &Value, key: &str) -> Result<f64, AgentError> {
    args.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| AgentError::BadArguments {
            tool: tool.to_owned(),
            detail: format!("`{key}` must be a number"),
        })
}

/// Reads a required string argument.
pub fn string<'a>(tool: &str, args: &'a Value, key: &str) -> Result<&'a str, AgentError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| AgentError::BadArguments {
            tool: tool.to_owned(),
            detail: format!("`{key}` must be text"),
        })
}

/// Reads an optional integer argument with a default.
pub fn integer_or(args: &Value, key: &str, default: i64) -> i64 {
    args.get(key).and_then(Value::as_i64).unwrap_or(default)
}

/// Short form of a number for summaries.
pub fn short(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_f64)
        .map_or_else(|| "?".to_owned(), |number| format!("{}", number.round()))
}
