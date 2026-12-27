// Lists the reminders Dendri has and the tasks it does on a schedule.
use dendri_core::i18n::t;
use serde_json::{json, Value};

use crate::plans::Repeat;
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "list_reminders",
        description: "List the user's reminders with their numbers and when each rings next, and the tasks Dendri does on a schedule.",
        kind: ToolKind::Observe,
        schema: || json!({ "type": "object", "properties": {} }),
        summarize: |_| t("Look at your reminders").to_owned(),
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, _args: &Value) -> Result<ToolOutput, AgentError> {
    let mut lines: Vec<String> = context
        .reminders
        .all()
        .iter()
        .map(|reminder| {
            let repeats = match &reminder.timing.repeat {
                Repeat::Once => String::new(),
                Repeat::Monthly => ", every month".to_owned(),
                Repeat::Days(days) => {
                    let names: Vec<String> = days.iter().map(ToString::to_string).collect();
                    format!(", every {}", names.join(", "))
                }
            };
            format!(
                "{}. {} ({}{repeats})",
                reminder.id,
                reminder.text,
                reminder.next.format("%A, %B %-d %Y, %H:%M")
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push("There are no reminders.".to_owned());
    }
    let scheduled = context.planned.known();
    if !scheduled.is_empty() {
        lines.push("Tasks on a schedule, changed in Settings, Workflows:".to_owned());
        lines.extend(scheduled);
    }
    Ok(ToolOutput::text(lines.join("\n")))
}
