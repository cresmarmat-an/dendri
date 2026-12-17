use dendri_desktop::HiddenOwnWindows;
use serde_json::{json, Value};

use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "drag",
        description: "Press the left button at one point of the last screenshot, move to another and release.",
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
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let from = context.to_screen(
        number("drag", args, "from_x")?,
        number("drag", args, "from_y")?,
    );
    let to = context.to_screen(number("drag", args, "to_x")?, number("drag", args, "to_y")?);
    let covered =
        dendri_desktop::own_window_at(from.0, from.1) || dendri_desktop::own_window_at(to.0, to.1);
    let _aside = covered.then(HiddenOwnWindows::hide);
    context.desktop.drag(from, to)?;
    Ok(ToolOutput::text("Dragged."))
}
