// Has Dendri do a task on its own later, once or again and again.
use dendri_core::tr;
use serde_json::{json, Value};

use crate::plans::{timing, PlannedTask};
use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "schedule_task";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Do a task later or on a schedule, such as \"every Friday at 5, sort my Downloads\". Dendri does it when the time comes; do not do it now unless the user asks for that too. For something the user does themselves, use set_reminder.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "request": { "type": "string", "description": "The task, as a full request that makes sense on its own later, without the time." },
                    "at": { "type": "string", "description": timing::AT_DESCRIPTION },
                    "repeat": timing::repeat_schema(),
                    "ask_first": { "type": "boolean", "description": "Ask the user before each time it starts. Leave out for yes; false only when they said not to ask." }
                },
                "required": ["request", "at"]
            })
        },
        summarize: |args| {
            let request = args.get("request").and_then(Value::as_str).unwrap_or_default();
            tr!("Schedule: {}", request.trim())
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let request = string(NAME, args, "request")?.trim();
    if request.is_empty() {
        return Err(AgentError::BadArguments {
            tool: NAME.to_owned(),
            detail: "`request` is empty".to_owned(),
        });
    }
    let timing = timing::from_args(NAME, args)?;
    let now = chrono::Local::now().naive_local();
    let Some(first) = timing.next_after(now) else {
        return Err(AgentError::Plan("that time has already passed".to_owned()));
    };
    context.planned.add(PlannedTask {
        request: request.to_owned(),
        timing,
        ask_first: args
            .get("ask_first")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    });
    Ok(ToolOutput {
        settled: true,
        ..ToolOutput::text(format!(
            "Scheduled. It first runs {}, while Dendri is open. The user can change or delete it in Settings, Workflows.",
            first.format("on %A, %B %-d %Y at %H:%M")
        ))
    })
}
