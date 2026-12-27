use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{
    control_schema, integer_or, place, real_pointer_schema, wants_real_pointer, ToolContext,
    ToolKind, ToolOutput, ToolSpec, CONTROL, REAL_POINTER,
};
use crate::AgentError;
use dendri_core::tr;

/// Most notches in one call, so one call cannot fling a page.
const MAX_NOTCHES: i64 = 25;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "scroll",
        description: "Scroll over a listed control by its number, or else at a point in the last screenshot. Positive `down` scrolls down, negative up; `right` works the same sideways. Units are wheel notches.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" }, "y": { "type": "number" },
                    CONTROL: control_schema(),
                    "down": { "type": "integer" }, "right": { "type": "integer" },
                    REAL_POINTER: real_pointer_schema()
                },
                "required": []
            })
        },
        summarize: |args| {
            let down = integer_or(args, "down", 0);
            if down >= 0 {
                tr!("Scroll down at {}", place(args))
            } else {
                tr!("Scroll up at {}", place(args))
            }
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
