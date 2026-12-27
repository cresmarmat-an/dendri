// Lists a folder the user handed to Dendri.
use dendri_core::tr;
use serde_json::{json, Value};

use crate::files;
use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "list_folder";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "List what is in a folder the user handed over, or in a folder inside it, with each item's path, kind and size.",
        kind: ToolKind::Observe,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The folder's full path, as given." }
                },
                "required": ["path"]
            })
        },
        summarize: |args| {
            let path = args.get("path").and_then(Value::as_str).unwrap_or_default();
            tr!("Look in {}", path.trim())
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let folder = context.handed.allowed(string(NAME, args, "path")?)?;
    files::list(&folder).map(ToolOutput::text)
}
