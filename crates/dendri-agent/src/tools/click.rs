use dendri_desktop::{Button, HiddenOwnWindows};
use serde_json::{json, Value};

use crate::tool::{integer_or, number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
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

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = context.to_screen(number("click", args, "x")?, number("click", args, "y")?);
    let button = button(args)?;
    let count = u32::try_from(integer_or(args, "count", 1)).unwrap_or(1);
    // A click on Dendri's own window would land on Dendri, so step it aside for the click.
    let _aside = dendri_desktop::own_window_at(x, y).then(HiddenOwnWindows::hide);
    context.move_pointer(x, y)?;
    context.desktop.click(button, count)?;
    Ok(ToolOutput::text("Clicked."))
}
