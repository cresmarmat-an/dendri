use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{
    integer_or, real_pointer_schema, short, wants_real_pointer, ToolContext, ToolKind, ToolOutput,
    ToolSpec, REAL_POINTER,
};
use crate::AgentError;

/// Most notches in one call, so one call cannot fling a page.
const MAX_NOTCHES: i64 = 25;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "scroll",
        description: "Scroll at a point in the last screenshot. Positive `down` scrolls down, negative up; `right` works the same sideways. Units are wheel notches.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" }, "y": { "type": "number" },
                    "down": { "type": "integer" }, "right": { "type": "integer" },
                    REAL_POINTER: real_pointer_schema()
                },
                "required": ["x", "y"]
            })
        },
        summarize: |args| {
            let down = integer_or(args, "down", 0);
            let direction = if down >= 0 { "down" } else { "up" };
            format!("Scroll {direction} at ({}, {})", short(args.get("x")), short(args.get("y")))
        },
        mark: Some(|context, args| {
            Ok(Mark::Scroll {
                at: point_arg("scroll", context, args)?,
                down: notches(args, "down"),
            })
        }),
        run,
    }
}

/// Wheel notches along one axis, held to what one call may scroll.
fn notches(args: &Value, key: &str) -> i32 {
    integer_or(args, key, 0).clamp(-MAX_NOTCHES, MAX_NOTCHES) as i32
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = point_arg("scroll", context, args)?;
    let down = notches(args, "down");
    let right = notches(args, "right");
    let how = context.act_at(
        (x, y),
        wants_real_pointer(args),
        |reach, ways| reach.scroll((x, y), down, right, ways),
        |desktop, glide| {
            desktop.move_to(x, y, glide)?;
            desktop.scroll(down, right)
        },
    )?;
    Ok(ToolOutput::text(format!("Scrolled {how}.")))
}
