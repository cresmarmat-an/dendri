use axon_desktop::{Desktop, Screenshot};
use serde_json::Value;

use crate::settings::ControlSettings;
use crate::AgentError;

/// Whether a tool only looks or changes something on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads state; never needs permission.
    Observe,
    /// Moves the pointer, clicks or types; asks first unless control mode is autonomous.
    Act,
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
    /// Where Axon last left the pointer, to notice the user taking it back.
    pub pointer_left_at: Option<(i32, i32)>,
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

    /// Moves the pointer the way the user configured.
    pub fn move_pointer(&mut self, x: i32, y: i32) -> Result<(), AgentError> {
        let glide = self.control.glide_pointer;
        self.desktop.move_to(x, y, glide)?;
        Ok(())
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
    pub run: fn(&mut ToolContext, &Value) -> Result<ToolOutput, AgentError>,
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
