// Draws a circle, an arrow or a note over any app, for the user to see.
use serde_json::{json, Value};

use crate::mark::{Mark, Sketch};
use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const TOOL: &str = "draw";
/// Longest label or note, in characters: a short sentence, not a paragraph.
const MAX_TEXT_CHARS: usize = 160;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Draw over the user's screen to explain or teach: a circle around something, \
            an arrow pointing at something, or a short note placed somewhere. Coordinates are in \
            the last screenshot's pixels. Only the user sees it: it is not in your screenshots and \
            it changes nothing on the computer. Use `highlight` for a plain box.",
        kind: ToolKind::Show,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "shape": { "type": "string", "enum": ["circle", "arrow", "note"] },
                    "x": { "type": "number", "description": "circle: left edge; arrow: where it starts; note: where it sits" },
                    "y": { "type": "number", "description": "circle: top edge; arrow: where it starts; note: where it sits" },
                    "width": { "type": "number", "exclusiveMinimum": 0, "description": "circle only" },
                    "height": { "type": "number", "exclusiveMinimum": 0, "description": "circle only" },
                    "to_x": { "type": "number", "description": "arrow only: where the tip points" },
                    "to_y": { "type": "number", "description": "arrow only: where the tip points" },
                    "text": { "type": "string", "maxLength": MAX_TEXT_CHARS, "description": "The note, or a label beside a circle or arrow" }
                },
                "required": ["shape", "x", "y"]
            })
        },
        summarize: |args| {
            let text = text(args);
            match args.get("shape").and_then(Value::as_str) {
                Some("note") if !text.is_empty() => format!("Note: {text}"),
                Some("arrow") if !text.is_empty() => format!("Point an arrow at {text}"),
                Some("circle") if !text.is_empty() => format!("Circle {text}"),
                _ => format!(
                    "Draw at ({}, {})",
                    short(args.get("x")),
                    short(args.get("y"))
                ),
            }
        },
        mark: Some(mark),
        run,
    }
}

fn text(args: &Value) -> String {
    args.get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect()
}

fn bad(detail: &str) -> AgentError {
    AgentError::BadArguments {
        tool: TOOL.into(),
        detail: detail.into(),
    }
}

fn mark(context: &ToolContext, args: &Value) -> Result<Mark, AgentError> {
    let x = number(TOOL, args, "x")?;
    let y = number(TOOL, args, "y")?;
    let label = text(args);
    let shape = args
        .get("shape")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (sketch, end) = match shape {
        "circle" => {
            let width = number(TOOL, args, "width")?;
            let height = number(TOOL, args, "height")?;
            if !(width > 0.0 && height > 0.0) {
                return Err(bad("`width` and `height` must be above 0"));
            }
            (Sketch::Circle, (x + width, y + height))
        }
        "arrow" => (
            Sketch::Arrow,
            (number(TOOL, args, "to_x")?, number(TOOL, args, "to_y")?),
        ),
        "note" if label.is_empty() => return Err(bad("a note needs `text`")),
        "note" => (Sketch::Note, (x, y)),
        _ => return Err(bad("`shape` must be circle, arrow or note")),
    };
    Ok(Mark::Area {
        top_left: context.to_screen(x, y),
        bottom_right: context.to_screen(end.0, end.1),
        label,
        sketch,
    })
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    mark(context, args)?;
    Ok(ToolOutput::text("Shown to the user."))
}
