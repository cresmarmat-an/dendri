use dendri_desktop::{Button, HiddenOwnWindows};
use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{integer_or, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "click",
        description: "Click at a point in the last screenshot. Use `count` 2 for a double click.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "count": { "type": "integer", "minimum": 1, "maximum": 3 }
                },
                "required": ["x", "y"]
            })
        },
        summarize: |args| {
            let button = args.get("button").and_then(Value::as_str).unwrap_or("left");
            let times = match integer_or(args, "count", 1) {
                2 => "Double-click",
                3 => "Triple-click",
                _ => "Click",
            };
            let prefix = if button == "left" {
                times.to_owned()
            } else {
                format!("{times} ({button})")
            };
            format!(
                "{prefix} at ({}, {})",
                short(args.get("x")),
                short(args.get("y"))
            )
        },
        mark: Some(|context, args| {
            Ok(Mark::Click {
                at: point_arg("click", context, args)?,
                count: count(args),
            })
        }),
        run,
    }
}

pub fn button(args: &Value) -> Result<Button, AgentError> {
    match args.get("button").and_then(Value::as_str).unwrap_or("left") {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(AgentError::BadArguments {
            tool: "click".into(),
            detail: format!("unknown button `{other}`"),
        }),
    }
}

fn count(args: &Value) -> u32 {
    u32::try_from(integer_or(args, "count", 1)).unwrap_or(1)
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = point_arg("click", context, args)?;
    let button = button(args)?;
    let count = count(args);
    // A click on Dendri's own window would land on Dendri, so step it aside for the click.
    let _aside = dendri_desktop::own_window_at(x, y).then(HiddenOwnWindows::hide);
    context.move_pointer(x, y)?;
    context.desktop.click(button, count)?;
    Ok(ToolOutput::text("Clicked."))
}
