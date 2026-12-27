/*!
    Opens an installed app by name in one step, the way the Start menu's search
    does, so opening an app needs no screenshot, no clicking through menus and
    no terminal command.
*/

use dendri_core::tr;
use serde_json::{json, Value};

use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "open_app";

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Open an installed app by its name, such as \"Notepad\", \"Spotify\" or \"Google Chrome\", the way the Start menu's search does. Use it whenever a task starts by opening an app; it does not need a screenshot first.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": { "name": { "type": "string", "description": "The app's name as the user said it." } },
                "required": ["name"]
            })
        },
        summarize: |args| {
            let name = args.get("name").and_then(Value::as_str).unwrap_or_default();
            tr!("Open {}", name.trim())
        },
        mark: None,
        run,
    }
}

/** The app comes up on its own time, so instead of a look at a screen that
may not show it yet, the result says which app was opened. */
fn run(_context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let name = string(NAME, args, "name")?;
    let opened = dendri_desktop::apps::open(name)?;
    let mut output = ToolOutput::text(format!(
        "Opened {opened}. It may take a moment to appear; take a screenshot before working in it."
    ));
    output.settled = true;
    Ok(output)
}
