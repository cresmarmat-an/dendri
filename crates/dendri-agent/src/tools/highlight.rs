// Draws a labeled box on the user's screen to show where Dendri is looking.
use serde_json::{json, Value};

use crate::mark::{Mark, Sketch};
use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

/// Longest label, in characters; a label is a few words, not a paragraph.
const MAX_LABEL_CHARS: usize = 60;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "highlight",
        description: "Draw a box with a short label around something in the last screenshot, \
            to show the user what you found or what you are about to use. Only the user sees it: \
            it is not in your screenshots and it changes nothing on the computer.",
        kind: ToolKind::Show,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "description": "Left edge" },
                    "y": { "type": "number", "description": "Top edge" },
                    "width": { "type": "number", "exclusiveMinimum": 0 },
                    "height": { "type": "number", "exclusiveMinimum": 0 },
                    "label": { "type": "string", "maxLength": MAX_LABEL_CHARS }
                },
                "required": ["x", "y", "width", "height"]
            })
        },
        summarize: |args| {
            let label = args
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if label.is_empty() {
                format!(
                    "Point out ({}, {})",
                    short(args.get("x")),
                    short(args.get("y"))
                )
            } else {
                format!("Point out {label}")
            }
        },
        mark: Some(mark),
        run,
    }
}

fn mark(context: &ToolContext, args: &Value) -> Result<Mark, AgentError> {
    let x = number("highlight", args, "x")?;
    let y = number("highlight", args, "y")?;
    let width = number("highlight", args, "width")?;
    let height = number("highlight", args, "height")?;
    if !(width > 0.0 && height > 0.0) {
        return Err(AgentError::BadArguments {
            tool: "highlight".into(),
            detail: "`width` and `height` must be above 0".into(),
        });
    }
    let label: String = args
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect();
    Ok(Mark::Area {
        top_left: context.to_screen(x, y),
        bottom_right: context.to_screen(x + width, y + height),
        label,
        sketch: Sketch::Box,
    })
}

fn run(_context: &mut ToolContext, _args: &Value) -> Result<ToolOutput, AgentError> {
    Ok(ToolOutput::text("Shown to the user."))
}
