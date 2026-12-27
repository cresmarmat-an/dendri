// Draws a labeled box on the user's screen to show where Dendri is looking.
use dendri_core::tr;
use std::time::Instant;

use serde_json::{json, Value};

use crate::drawing;
use crate::tool::{place, ToolContext, ToolKind, ToolOutput, ToolSpec, CONTROL};
use crate::AgentError;

const TOOL: &str = "highlight";
/// Longest label, in characters; a label is a few words, not a paragraph.
const MAX_LABEL_CHARS: usize = 60;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Put a plain box with a short label around something in the last \
            screenshot, to show the user what you found or what you are about to use. Only the \
            user sees it: it is not in your screenshots and it changes nothing on the computer.",
        kind: ToolKind::Show,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    CONTROL: { "type": "integer", "minimum": 1, "description": "The number of a listed control to box, instead of x, y, width and height" },
                    "x": { "type": "number", "description": "Left edge" },
                    "y": { "type": "number", "description": "Top edge" },
                    "width": { "type": "number", "exclusiveMinimum": 0 },
                    "height": { "type": "number", "exclusiveMinimum": 0 },
                    "label": { "type": "string", "maxLength": MAX_LABEL_CHARS }
                }
            })
        },
        summarize: |args| match label(args).as_str() {
            "" => tr!("Point out {}", place(args)),
            label => tr!("Point out {}", label),
        },
        mark: None,
        run,
    }
}

fn label(args: &Value) -> String {
    args.get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect()
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let mut item = json!({ "shape": "rounded_box", "text": label(args) });
    for key in [CONTROL, "x", "y", "width", "height"] {
        if let Some(value) = args.get(key) {
            item[key] = value.clone();
        }
    }
    let mut drawing = drawing::read_item(&item, &context.surface()?).map_err(|detail| {
        AgentError::BadArguments {
            tool: TOOL.to_owned(),
            detail,
        }
    })?;
    drawing.hint = true;
    // A system that cannot show the box loses nothing the task depends on.
    if context.board.can_show() {
        context.board.add(drawing, Instant::now());
    }
    Ok(ToolOutput::text("Shown to the user."))
}
