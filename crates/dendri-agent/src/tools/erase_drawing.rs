// Takes drawings off the screen, one by name or all of them.
use dendri_core::{i18n::t, tr};
use std::time::Instant;

use serde_json::{json, Value};

use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const TOOL: &str = "erase_drawing";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Erase what you drew on the screen: the drawings or groups named, or all \
            of them when no name is given. Lines that join an erased drawing go with it.",
        kind: ToolKind::Show,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "names": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "The drawings to erase, as `draw` named them. Leave out to erase everything."
                    }
                }
            })
        },
        summarize: |args| match names(args).as_slice() {
            [] => t("Erase the drawings").to_owned(),
            names => tr!("Erase {}", names.join(", ")),
        },
        mark: None,
        run,
    }
}

/// The names given, as a list or as one name alone.
fn names(args: &Value) -> Vec<String> {
    let given = match args.get("names").or_else(|| args.get("name")) {
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(name)) => vec![name.as_str()],
        _ => Vec::new(),
    };
    given
        .into_iter()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let names = names(args);
    let now = Instant::now();
    if names.is_empty() {
        return Ok(ToolOutput::text(match context.board.erase_all(now) {
            0 => "Nothing was drawn on the screen.",
            _ => "Erased everything drawn on the screen.",
        }));
    }
    let erased = context
        .board
        .erase(&names, now)
        .map_err(|detail| AgentError::BadArguments {
            tool: TOOL.to_owned(),
            detail,
        })?;
    Ok(ToolOutput::text(format!("Erased {}.", erased.join(", "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_as_a_list_or_alone() {
        assert_eq!(names(&json!({ "names": ["a", " ", "b "] })), ["a", "b"]);
        assert_eq!(names(&json!({ "names": "a" })), ["a"]);
        assert_eq!(names(&json!({ "name": "a" })), ["a"]);
        assert!(names(&json!({})).is_empty());
        assert!(names(&json!({ "names": 4 })).is_empty());
    }
}
