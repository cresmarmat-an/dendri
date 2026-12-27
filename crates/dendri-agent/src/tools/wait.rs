use std::time::Duration;

use dendri_core::tr;
use serde_json::{json, Value};

use crate::tool::{ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

/// Longest single wait, so a run cannot stall for long.
const MAX_SECONDS: f64 = 10.0;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "wait",
        description: "Wait for something on screen to finish, such as a page loading.",
        kind: ToolKind::Observe,
        schema: || {
            json!({
                "type": "object",
                "properties": { "seconds": { "type": "number", "minimum": 0.1, "maximum": MAX_SECONDS } },
                "required": ["seconds"]
            })
        },
        summarize: |args| {
            tr!(
                "Wait {}s",
                args.get("seconds").and_then(Value::as_f64).unwrap_or(1.0)
            )
        },
        mark: None,
        run,
    }
}

fn run(_context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let seconds = args
        .get("seconds")
        .and_then(Value::as_f64)
        .unwrap_or(1.0)
        .clamp(0.1, MAX_SECONDS);
    std::thread::sleep(Duration::from_secs_f64(seconds));
    Ok(ToolOutput::text(format!("Waited {seconds:.1} seconds.")))
}
