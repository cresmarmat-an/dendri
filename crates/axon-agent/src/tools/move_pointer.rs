use serde_json::{json, Value};

use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "move_pointer",
        description: "Move the pointer to a point in the last screenshot without clicking, for example to show a tooltip.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": { "x": { "type": "number" }, "y": { "type": "number" } },
                "required": ["x", "y"]
            })
        },
        summarize: |args| format!("Move the pointer to ({}, {})", short(args.get("x")), short(args.get("y"))),
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = context.to_screen(
        number("move_pointer", args, "x")?,
        number("move_pointer", args, "y")?,
    );
    context.move_pointer(x, y)?;
    Ok(ToolOutput::text("Moved the pointer."))
}
