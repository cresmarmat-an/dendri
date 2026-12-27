use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{control_schema, place, ToolContext, ToolKind, ToolOutput, ToolSpec, CONTROL};
use crate::AgentError;
use dendri_core::tr;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "move_pointer",
        description: "Move the pointer to a listed control by its number, or else to a point in the last screenshot, without clicking, for example to show a tooltip.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    CONTROL: control_schema()
                },
                "required": []
            })
        },
        summarize: |args| tr!("Move the pointer to {}", place(args)),
        mark: Some(|context, args| Ok(Mark::Point(point_arg("move_pointer", context, args)?))),
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = point_arg("move_pointer", context, args)?;
    context.point_at((x, y));
    Ok(ToolOutput::text(
        "Moved Dendri's pointer there; the app was told the mouse is over it.",
    ))
}
