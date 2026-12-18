use serde_json::{json, Value};

use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "cursor_position",
        description: "Report where the pointer is, in the last screenshot's coordinates.",
        kind: ToolKind::Observe,
        schema: || json!({ "type": "object", "properties": {} }),
        summarize: |_| "Check where the pointer is".to_owned(),
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, _args: &Value) -> Result<ToolOutput, AgentError> {
    let (x, y) = context.desktop.pointer()?;
    let text = match context
        .last_screenshot
        .as_ref()
        .and_then(|shot| shot.from_screen(x, y))
    {
        Some((shot_x, shot_y)) => format!(
            "The pointer is at ({}, {}) in the last screenshot.",
            shot_x.round(),
            shot_y.round()
        ),
        None => format!("The pointer is at screen pixel ({x}, {y}), outside the last screenshot."),
    };
    Ok(ToolOutput::text(text))
}
