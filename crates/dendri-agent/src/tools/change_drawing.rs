// Changes a drawing that is on the screen, or brings back one that just left.
use dendri_core::{i18n::t, tr};
use std::time::Instant;

use serde_json::{json, Value};

use crate::drawing;
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const TOOL: &str = "change_drawing";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Change something you drew, or a whole group: its color, fill, thickness, \
            size, place, turn or words, or whether it stays, such as for \"make it bigger\", \"fill it light blue\" \
            or \"leave it there\". Give only what changes. A drawing that already left comes \
            back with the change.",
        kind: ToolKind::Show,
        schema: || {
            let mut properties = drawing::style_schema();
            let changes = json!({
                "name": { "type": "string", "description": "Which drawing, as `draw` named it, or a group. Leave out for the newest." },
                "scale": { "type": "number", "exclusiveMinimum": 0, "description": "How many times as large: 1.5 is half again bigger, 0.5 half the size" },
                "move_x": { "type": "number", "description": "Screenshot pixels to move right, negative for left" },
                "move_y": { "type": "number", "description": "Screenshot pixels to move down, negative for up" },
                "keep": { "type": "boolean", "description": "true leaves it until it is erased, false lets it leave by itself" },
                "seconds": { "type": "number", "description": "How long it stays from now" }
            });
            if let Value::Object(changes) = changes {
                properties.extend(changes);
            }
            json!({ "type": "object", "properties": properties })
        },
        summarize: |args| match name(args) {
            "" => t("Change the drawing").to_owned(),
            name => tr!("Change the drawing \"{}\"", name),
        },
        mark: None,
        run,
    }
}

fn name(args: &Value) -> &str {
    args.get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let ratio = context
        .last_screenshot
        .as_ref()
        .map_or(1.0, |shot| f64::from(shot.ratio));
    let changed = context
        .board
        .change(name(args), Instant::now(), |drawings| {
            drawing::read_change(args, drawings, ratio)
        })
        .map_err(|detail| AgentError::BadArguments {
            tool: TOOL.to_owned(),
            detail,
        })?;
    Ok(ToolOutput::text(format!(
        "Changed \"{}\".",
        changed.join("\", \"")
    )))
}
