use dendri_core::tr;
use dendri_desktop::controls::Control;
use dendri_desktop::Button;
use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{
    control_schema, integer_or, place, real_pointer_schema, wants_real_pointer, ToolContext,
    ToolKind, ToolOutput, ToolSpec, CONTROL, REAL_POINTER,
};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "click",
        description: "Click a listed control by its number, or else a point in the last screenshot. Use `count` 2 for a double click.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    CONTROL: control_schema(),
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "count": { "type": "integer", "minimum": 1, "maximum": 3 },
                    REAL_POINTER: real_pointer_schema()
                },
                "required": []
            })
        },
        summarize: |args| {
            let button = args.get("button").and_then(Value::as_str).unwrap_or("left");
            let count = integer_or(args, "count", 1);
            match (button, count) {
                ("right", _) => tr!("Right-click {}", place(args)),
                ("middle", _) => tr!("Middle-click {}", place(args)),
                (_, 2) => tr!("Double-click {}", place(args)),
                (_, 3) => tr!("Triple-click {}", place(args)),
                _ => tr!("Click {}", place(args)),
            }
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

/// A control in a few words, such as `button "Save"`.
pub fn describe(control: &Control) -> String {
    if control.name.is_empty() {
        control.role.to_owned()
    } else {
        format!("{} \"{}\"", control.role, control.name)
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

/** A listed control is clicked through itself where it allows, so the click
reaches that control even when something covers its spot; anything else is
clicked at its point. */
fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = point_arg("click", context, args)?;
    let listed = context.control_arg(args)?;
    let button = button(args)?;
    let count = count(args);
    let how = context.act_at(
        (x, y),
        wants_real_pointer(args),
        |reach, ways| {
            listed
                .as_ref()
                .filter(|_| ways.automation)
                .and_then(|control| reach.click_control(control, button, count))
                .or_else(|| reach.click((x, y), button, count, ways))
        },
        |desktop, glide| {
            desktop.move_to(x, y, glide)?;
            desktop.click(button, count)
        },
    )?;
    let what = listed.map_or_else(String::new, |control| {
        format!(" the {}", describe(&control))
    });
    Ok(ToolOutput::text(format!("Clicked{what} {how}.")))
}
