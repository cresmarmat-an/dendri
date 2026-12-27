use dendri_core::tr;
use dendri_desktop::{Button, Key};
use serde_json::{json, Value};

use crate::mark::{point_arg, Mark};
use crate::tool::{
    control_schema, place, real_pointer_schema, string, wants_real_pointer, ToolContext, ToolKind,
    ToolOutput, ToolSpec, CONTROL, REAL_POINTER,
};
use crate::AgentError;

/// Characters shown in the permission prompt before the text is cut.
const PREVIEW_CHARS: usize = 60;
/// The key held with A to select all text in a field.
#[cfg(target_os = "macos")]
const SELECT_ALL_MODIFIER: Key = Key::Meta;
#[cfg(not(target_os = "macos"))]
const SELECT_ALL_MODIFIER: Key = Key::Control;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "fill_field",
        description: "Replace all the text of a listed field by its number, or of the field at a point in the last screenshot, without the keyboard where the app allows. Use type_text to add to text instead.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    CONTROL: control_schema(),
                    "text": { "type": "string" },
                    REAL_POINTER: real_pointer_schema()
                },
                "required": ["text"]
            })
        },
        summarize: |args| {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            let preview: String = text.chars().take(PREVIEW_CHARS).collect();
            let cut = if text.chars().count() > PREVIEW_CHARS {
                "..."
            } else {
                ""
            };
            tr!("Fill the field at {} with \"{}{}\"", place(args), preview, cut)
        },
        mark: Some(|context, args| {
            Ok(Mark::Click {
                at: point_arg("fill_field", context, args)?,
                count: 1,
            })
        }),
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let at = point_arg("fill_field", context, args)?;
    let listed = context.control_arg(args)?;
    let text = string("fill_field", args, "text")?;
    context.refuse_password(Some(at))?;
    let real_pointer = wants_real_pointer(args);
    context.hand_at = Some(at);
    let direct = !real_pointer
        && context.ways_at(at).automation
        && listed
            .as_ref()
            .and_then(|control| context.reach.set_control_text(control, text))
            .or_else(|| context.reach.set_text(at, text))
            .is_some();
    if direct {
        return Ok(ToolOutput::text(
            "Filled the field through the control itself.",
        ));
    }
    // The field takes no text directly, so click into it, select what is there and type over it.
    let how = context.act_at(
        at,
        real_pointer,
        |reach, ways| reach.click(at, Button::Left, 1, ways),
        |desktop, glide| {
            desktop.move_to(at.0, at.1, glide)?;
            desktop.click(Button::Left, 1)
        },
    )?;
    context
        .desktop
        .press_combo(&[SELECT_ALL_MODIFIER, Key::Unicode('a')])?;
    context.desktop.type_text(text)?;
    Ok(ToolOutput::text(format!(
        "Clicked into the field {how}, selected its text and typed over it."
    )))
}
