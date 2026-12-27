use serde_json::{json, Value};

use crate::tool::{integer_or, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;
use dendri_core::i18n::t;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "screenshot",
        description: "Take a screenshot of the display under the pointer (or the display at `display`). Dendri's own windows are left out. Later coordinates refer to this image.",
        kind: ToolKind::Observe,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "display": { "type": "integer", "minimum": 0, "description": "Display index; leave out for the one under the pointer." }
                }
            })
        },
        summarize: |_| t("Look at the screen").to_owned(),
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let display = usize::try_from(integer_or(args, "display", -1)).ok();
    context.look(display)
}
