// Sets a reminder that Dendri rings itself, with no app needed.
use chrono::{Local, NaiveDateTime};
use dendri_core::tr;
use serde_json::{json, Value};

use crate::plans::timing::{self, Repeat, Timing};
use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "set_reminder";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Remind the user of something at a time, once or repeating. Dendri itself shows and says it, so no calendar or clock app is needed. Work out the date and time from the current time given with the request.",
        kind: ToolKind::Local,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "What to remind them of, short, in their own language and words, such as \"Call Mom\"." },
                    "at": { "type": "string", "description": timing::AT_DESCRIPTION },
                    "repeat": timing::repeat_schema()
                },
                "required": ["text", "at"]
            })
        },
        summarize: |args| {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            tr!("Set a reminder: {}", text.trim())
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let timing = timing::from_args(NAME, args)?;
    let now = Local::now().naive_local();
    let kept = context
        .reminders
        .add(string(NAME, args, "text")?, timing, now)
        .map_err(|error| AgentError::Plan(error.to_string()))?;
    Ok(ToolOutput::text(format!(
        "Reminder {} is set. It rings {}. The user can see it in Settings, Reminders.",
        kept.id,
        spoken(kept.next, &kept.timing)
    )))
}

/// When something happens, for the model.
fn spoken(next: NaiveDateTime, timing: &Timing) -> String {
    let next = next.format("on %A, %B %-d %Y at %H:%M");
    match timing.repeat {
        Repeat::Once => next.to_string(),
        Repeat::Days(_) | Repeat::Monthly => format!("{next} and repeats after that"),
    }
}
