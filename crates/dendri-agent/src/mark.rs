/*!
    What Dendri points at on the screen while it works, so the user can follow
    along. The app draws these on a click-through layer over every other window;
    they never reach the model, because Dendri's windows are left out of its
    screenshots.
*/

use serde_json::Value;

use crate::tool::{number, ToolContext, CONTROL};
use crate::AgentError;

/// A point on the screen in physical pixels.
pub type ScreenPoint = (i32, i32);

/// One thing to show, in physical screen pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// The pointer goes here without pressing anything.
    Point(ScreenPoint),
    /// A click, `count` times, at this point.
    Click { at: ScreenPoint, count: u32 },
    /// The left button is pressed at `from` and released at `to`.
    Drag { from: ScreenPoint, to: ScreenPoint },
    /// The wheel turns here; positive `down` scrolls down.
    Scroll { at: ScreenPoint, down: i32 },
    /** Something drawn over the screen for the user: a box or a circle around
    `top_left` to `bottom_right`, an arrow from `top_left` to `bottom_right`,
    or a note at `top_left` whose text is `label`. */
    Area {
        top_left: ScreenPoint,
        bottom_right: ScreenPoint,
        label: String,
        sketch: Sketch,
    },
}

/// How an `Area` mark is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sketch {
    #[default]
    Box,
    Circle,
    Arrow,
    Note,
}

impl Mark {
    /// Where Dendri's pointer ends up for this mark; `None` for a box.
    pub fn pointer(&self) -> Option<ScreenPoint> {
        match self {
            Mark::Point(at) | Mark::Click { at, .. } | Mark::Scroll { at, .. } => Some(*at),
            Mark::Drag { to, .. } => Some(*to),
            Mark::Area { .. } => None,
        }
    }

    /// Where Dendri's pointer goes before acting: a drag starts at `from`.
    pub fn start(&self) -> Option<ScreenPoint> {
        match self {
            Mark::Drag { from, .. } => Some(*from),
            other => other.pointer(),
        }
    }

    /// A point inside the mark, to tell which display it is on.
    pub fn anchor(&self) -> ScreenPoint {
        match self {
            Mark::Point(at) | Mark::Click { at, .. } | Mark::Scroll { at, .. } => *at,
            Mark::Drag { from, .. } => *from,
            Mark::Area { top_left, .. } => *top_left,
        }
    }
}

/// When a mark is shown: before Dendri asks to act, or as it acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkStage {
    /** Dendri's pointer is on its way, or waits there for the user's answer;
    nothing has happened yet. */
    Planned,
    /// The action is happening now.
    Doing,
}

/// Works out where a call lands from its arguments, without running it.
pub type Locate = fn(&ToolContext, &Value) -> Result<Mark, AgentError>;

/** Where a tool acts on the screen: the exact middle of the listed control
it names, or else its `x` and `y` mapped from screenshot pixels. */
pub fn point_arg(
    tool: &str,
    context: &ToolContext,
    args: &Value,
) -> Result<ScreenPoint, AgentError> {
    if let Some(control) = args.get(CONTROL).and_then(Value::as_u64) {
        return context.listed(control).map(|control| control.center());
    }
    Ok(context.to_screen(number(tool, args, "x")?, number(tool, args, "y")?))
}
