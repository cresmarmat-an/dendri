// Saves one short note about the user, so Dendri understands them better over time.
use dendri_core::tr;
use serde_json::{json, Value};

use crate::memory::{self, Remembered, MAX_NOTE_CHARS};
use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "remember",
        description: "Keep one short note about the user for later requests: a lasting \
            preference, habit or fact, such as \"Prefers dark mode.\" Never a secret, \
            a password, a code, money or health details, or a copy of the conversation.",
        kind: ToolKind::Local,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "note": { "type": "string", "maxLength": MAX_NOTE_CHARS }
                },
                "required": ["note"]
            })
        },
        summarize: |args| {
            let note = args.get("note").and_then(Value::as_str).unwrap_or_default();
            tr!("Remember: {}", note.trim())
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let note =
        args.get("note")
            .and_then(Value::as_str)
            .ok_or_else(|| AgentError::BadArguments {
                tool: "remember".into(),
                detail: "`note` must be text".into(),
            })?;
    let reply = match context.memory.remember(note) {
        Ok(Remembered::Saved(_)) => "Saved. The user can see and change it in Settings.".to_owned(),
        Ok(Remembered::AlreadyKnown) => "Already remembered.".to_owned(),
        Ok(Remembered::Off) => "The user has memory switched off, so nothing was saved.".to_owned(),
        Err(memory::MemoryError::Save(detail)) => {
            return Err(AgentError::Io(std::io::Error::other(format!(
                "could not save the note: {detail}"
            ))))
        }
        Err(refused) => format!("Not saved: {refused}."),
    };
    Ok(ToolOutput::text(reply))
}
