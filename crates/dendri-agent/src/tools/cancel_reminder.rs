// Deletes one of the user's reminders.
use dendri_core::tr;
use serde_json::{json, Value};

use crate::tool::{number, short, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "cancel_reminder";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Delete a reminder by its number from list_reminders. To change one, delete it and set a new one.",
        kind: ToolKind::Local,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1, "description": "The reminder's number." }
                },
                "required": ["id"]
            })
        },
        summarize: |args| tr!("Delete reminder {}", short(args.get("id"))),
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let id = number(NAME, args, "id")? as u64;
    context
        .reminders
        .remove(id)
        .map_err(|error| AgentError::Plan(error.to_string()))?;
    Ok(ToolOutput::text(format!("Reminder {id} is deleted.")))
}
