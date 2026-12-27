use serde_json::{json, Value};

use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;
use dendri_core::tr;

/// Characters shown in the permission prompt before the text is cut.
const PREVIEW_CHARS: usize = 60;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "type_text",
        description: "Type text at the current focus, as if from the keyboard. Use press_keys for shortcuts and Enter.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"]
            })
        },
        summarize: |args| {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            let preview: String = text.chars().take(PREVIEW_CHARS).collect();
            let cut = if text.chars().count() > PREVIEW_CHARS { "..." } else { "" };
            tr!("Type \"{}{}\"", preview, cut)
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let text = string("type_text", args, "text")?;
    context.refuse_password(None)?;
    context.desktop.type_text(text)?;
    Ok(ToolOutput::text(format!(
        "Typed {} characters.",
        text.chars().count()
    )))
}
