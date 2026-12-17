use serde_json::{json, Value};

use crate::tool::{integer_or, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "screenshot",
        description: "Take a screenshot of the display under the pointer (or the display at `display`). Axon's own windows are left out. Later coordinates refer to this image.",
        kind: ToolKind::Observe,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "display": { "type": "integer", "minimum": 0, "description": "Display index; leave out for the one under the pointer." }
                }
            })
        },
        summarize: |_| "Look at the screen".to_owned(),
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let display = usize::try_from(integer_or(args, "display", -1)).ok();
    let pointer = context.desktop.pointer()?;
    let shot = axon_desktop::capture(display, pointer, context.control.screenshot_max_edge)?;
    let format = context.control.image_format;
    let bytes = shot.encode(format, context.control.jpeg_quality)?;
    let mut text = format!(
        "Screenshot of display {} ({}), {}x{} pixels.",
        shot.display.index,
        shot.display.name,
        shot.image.width(),
        shot.image.height()
    );
    if let Some((x, y)) = shot.from_screen(pointer.0, pointer.1) {
        text.push_str(&format!(
            " The pointer is at ({}, {}).",
            x.round(),
            y.round()
        ));
    }
    context.last_screenshot = Some(shot);
    Ok(ToolOutput {
        text,
        image: Some((bytes, format.mime())),
    })
}
