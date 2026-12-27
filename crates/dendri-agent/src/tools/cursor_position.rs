use serde_json::{json, Value};

use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;
use dendri_core::i18n::t;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "cursor_position",
        description: "Report where your own pointer is, in the last screenshot's coordinates. The user's pointer is theirs and you do not move it.",
        kind: ToolKind::Observe,
        schema: || json!({ "type": "object", "properties": {} }),
        summarize: |_| t("Check where Dendri's pointer is").to_owned(),
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, _args: &Value) -> Result<ToolOutput, AgentError> {
    let Some((x, y)) = context.hand_at else {
        return Ok(ToolOutput::text(
            "Your pointer has not moved yet in this task; it appears where you first act.",
        ));
    };
    let text = match context
        .last_screenshot
        .as_ref()
        .and_then(|shot| shot.from_screen(x, y))
    {
        Some((shot_x, shot_y)) => format!(
            "Your pointer is at ({}, {}) in the last screenshot.",
            shot_x.round(),
            shot_y.round()
        ),
        None => format!("Your pointer is at screen pixel ({x}, {y}), outside the last screenshot."),
    };
    Ok(ToolOutput::text(text))
}
