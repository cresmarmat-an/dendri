use std::sync::Arc;

use dendri_desktop::{
    Desktop, DesktopError, HiddenOwnWindows, Reach, Route, Screenshot, Ways, WindowAt,
};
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
    /** The tool already knows what it did, so no look at the screen follows,
    such as opening an app that has not appeared yet. */
    pub settled: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// State shared by tool calls during a run. Lives on the executor's thread.
pub struct ToolContext {
    pub desktop: Desktop,
    /// Reaches apps without the user's pointer.
    pub reach: Reach,
    pub control: ControlSettings,
    /// The last screenshot, used to map its coordinates back to the screen.
    pub last_screenshot: Option<Screenshot>,
    /// Where Dendri's own pointer is, in screen pixels; the user's pointer is theirs.
    pub hand_at: Option<(i32, i32)>,
    /// Lines for the user about this call, such as a borrowed pointer, shown as it runs.
    pub notices: Vec<String>,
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
        let pointer = match self.hand_at {
            Some(hand) => hand,
            None => self.desktop.pointer()?,
        };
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
        let whose = if self.hand_at.is_some() {
            "Your pointer"
        } else {
            "The user's pointer"
        };
        if let Some((x, y)) = shot.from_screen(pointer.0, pointer.1) {
            text.push_str(&format!(" {whose} is at ({}, {}).", x.round(), y.round()));
        }
        self.glimpse = Some(glimpse(&shot, self.control.live_view_edge));
        self.last_screenshot = Some(shot);
        Ok(ToolOutput {
            text,
            image: Some((bytes, format.mime())),
            settled: false,
        })
    }

    /// Moves Dendri's own pointer and lets the app there see it hover. The user's pointer stays put.
    pub fn point_at(&mut self, at: (i32, i32)) {
        self.hand_at = Some(at);
        let ways = self.ways_at(at);
        self.reach.hover(at, ways);
    }

    /**
        Does something at `at` without the user's pointer where the app allows,
        and otherwise with the real pointer for a moment. `reach` tries the ways
        the app takes; `by_hand` does the same with real input. Says in plain
        words how it went, for the model.
    */
    pub fn act_at(
        &mut self,
        at: (i32, i32),
        real_pointer: bool,
        reach: impl FnOnce(&Reach, Ways) -> Option<Route>,
        by_hand: impl FnOnce(&mut Desktop, bool) -> Result<(), DesktopError>,
    ) -> Result<&'static str, AgentError> {
        self.hand_at = Some(at);
        let window = self.reach.window_at(at);
        let ways = self.ways_for(window.as_ref());
        if !real_pointer && ways.any() {
            if let Some(route) = reach(&self.reach, ways) {
                return Ok(match route {
                    Route::Automation(_) => "through the control itself",
                    Route::Messages => "by sending the click to its window",
                });
            }
        }
        self.borrow_pointer(window.as_ref(), &[at], by_hand)?;
        Ok("with the real pointer, which then went back where it was")
    }

    /// The ways the app at a point takes input without the real pointer.
    pub fn ways_at(&self, at: (i32, i32)) -> Ways {
        self.ways_for(self.reach.window_at(at).as_ref())
    }

    /// The ways an app takes input, from the user's lists.
    fn ways_for(&self, window: Option<&WindowAt>) -> Ways {
        let Some(window) = window else {
            return Ways::ALL;
        };
        if window.matches(&self.control.real_input_apps) {
            return Ways::NONE;
        }
        if window.matches(&self.control.automation_only_apps) {
            return Ways {
                automation: true,
                messages: false,
            };
        }
        Ways::ALL
    }

    /**
        Uses the real pointer for one action that touches `touches` and ends at
        the last of them, then puts it back where the user left it. If the user
        moves it away meanwhile, it stays with them and the run stops.
    */
    pub fn borrow_pointer(
        &mut self,
        window: Option<&WindowAt>,
        touches: &[(i32, i32)],
        by_hand: impl FnOnce(&mut Desktop, bool) -> Result<(), DesktopError>,
    ) -> Result<(), AgentError> {
        let app = window
            .map(|window| window.program.as_str())
            .filter(|program| !program.is_empty())
            .unwrap_or("This app")
            .to_owned();
        if !self.control.borrow_real_pointer {
            return Err(AgentError::NeedsRealPointer { app });
        }
        let Some(&ends_at) = touches.last() else {
            return Ok(());
        };
        // A real click on Dendri's own window would land on Dendri, so it steps aside.
        let covered = touches
            .iter()
            .any(|&(x, y)| dendri_desktop::own_window_at(x, y));
        let _aside = covered.then(HiddenOwnWindows::hide);
        let home = self.desktop.pointer()?;
        let reason = self.borrow_reason(window, &app);
        self.notices.push(format!(
            "Using your pointer for a moment: {reason}. It goes back where it was."
        ));
        let acted = by_hand(&mut self.desktop, self.control.glide_pointer);
        let now = self.desktop.pointer()?;
        let limit = self.control.take_back_distance;
        if limit > 0 && moved_beyond(ends_at, now, limit) {
            return Err(AgentError::UserTookOver);
        }
        self.desktop.move_to(home.0, home.1, false)?;
        acted.map_err(AgentError::from)
    }

    /// Why the real pointer is needed, in words for the user.
    fn borrow_reason(&self, window: Option<&WindowAt>, app: &str) -> String {
        if !self.reach.available() {
            return "this system has no other way to act on apps yet".to_owned();
        }
        if self.ways_for(window).any() {
            format!("{app} needs real mouse input for this")
        } else {
            format!("{app} only takes real mouse input")
        }
    }
}

/// Whether the pointer went further than `limit` pixels from `from`.
pub fn moved_beyond(from: (i32, i32), to: (i32, i32), limit: u32) -> bool {
    let dx = f64::from(to.0 - from.0);
    let dy = f64::from(to.1 - from.1);
    (dx * dx + dy * dy).sqrt() > f64::from(limit)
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

/// The argument that asks for the user's real pointer, for a call that had no effect.
pub const REAL_POINTER: &str = "real_pointer";

/// Whether the model asked to use the real pointer for this call.
pub fn wants_real_pointer(args: &Value) -> bool {
    args.get(REAL_POINTER)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The schema entry for `real_pointer`, shared by the tools that take it.
pub fn real_pointer_schema() -> Value {
    json!({
        "type": "boolean",
        "description": "Leave out at first: Dendri acts without the user's pointer. Set true only to retry a call that had no effect, which then uses the user's real pointer for a moment and puts it back."
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_jitter_is_not_a_takeover() {
        assert!(!moved_beyond((100, 100), (110, 105), 24));
        assert!(moved_beyond((100, 100), (140, 100), 24));
    }

    #[test]
    fn the_real_pointer_is_used_only_when_asked() {
        assert!(!wants_real_pointer(&json!({})));
        assert!(!wants_real_pointer(&json!({ REAL_POINTER: false })));
        assert!(wants_real_pointer(&json!({ REAL_POINTER: true })));
    }
}
