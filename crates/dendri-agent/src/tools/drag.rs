use serde_json::{json, Value};

use crate::mark::{Mark, ScreenPoint};
use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "drag",
        description: "Press the left button at one point of the last screenshot, move to another and release. Windows only lets a real pointer drag, so this borrows the user's pointer for a moment and puts it back; prefer other tools when they can do the job.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "from_x": { "type": "number" }, "from_y": { "type": "number" },
                    "to_x": { "type": "number" }, "to_y": { "type": "number" }
                },
                "required": ["from_x", "from_y", "to_x", "to_y"]
            })
        },
        summarize: |args| {
            format!(
                "Drag from ({}, {}) to ({}, {})",
                short(args.get("from_x")),
                short(args.get("from_y")),
                short(args.get("to_x")),
                short(args.get("to_y"))
            )
        },
        mark: Some(|context, args| {
            let (from, to) = ends(context, args)?;
            Ok(Mark::Drag { from, to })
        }),
        run,
    }
}

/// Where the drag starts and ends, in screen pixels.
fn ends(context: &ToolContext, args: &Value) -> Result<(ScreenPoint, ScreenPoint), AgentError> {
    let from = context.to_screen(
        number("drag", args, "from_x")?,
        number("drag", args, "from_y")?,
    );
    let to = context.to_screen(number("drag", args, "to_x")?, number("drag", args, "to_y")?);
    Ok((from, to))
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (from, to) = ends(context, args)?;
    context.hand_at = Some(to);
    // Windows checks the real buttons during a drag, so a drag always needs the real pointer.
    let window = context.reach.window_at(from);
    context.borrow_pointer(window.as_ref(), &[from, to], |desktop, _| {
        desktop.drag(from, to)
    })?;
    Ok(ToolOutput::text(
        "Dragged with the real pointer, which then went back where it was.",
    ))
}
