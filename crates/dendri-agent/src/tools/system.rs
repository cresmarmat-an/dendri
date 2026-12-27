/*!
    Changes the computer itself in one step: speaker volume, screen brightness,
    and the user's window (minimize, maximize, restore, snap to a side, or
    switch to another open app). Each is a single system call, so it needs no
    screenshot and no clicking through settings.
*/

use dendri_core::tr;
use dendri_desktop::system::{self, Level, WindowAction};
use dendri_desktop::Key;
use serde_json::{json, Value};

use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "system";
/// Every action the tool takes, as the model names it.
const ACTIONS: &[&str] = &[
    "volume_up",
    "volume_down",
    "set_volume",
    "mute",
    "unmute",
    "brightness_up",
    "brightness_down",
    "set_brightness",
    "minimize",
    "maximize",
    "restore",
    "snap_left",
    "snap_right",
    "switch_to",
];

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Change the volume or the screen's brightness, minimize, maximize, restore or snap the user's window, or switch to an open app, in one step. Faster than finding the setting on screen.",
        kind: ToolKind::Act,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ACTIONS },
                    "percent": { "type": "integer", "minimum": 0, "maximum": 100, "description": "For set_volume and set_brightness." },
                    "app": { "type": "string", "description": "For switch_to: the app or window title, as the user said it." }
                },
                "required": ["action"]
            })
        },
        summarize: |args| {
            let action = args.get("action").and_then(Value::as_str).unwrap_or_default();
            let percent = args.get("percent").and_then(Value::as_u64);
            let app = args.get("app").and_then(Value::as_str).unwrap_or_default();
            match (action, percent) {
                ("switch_to", _) => tr!("Switch to {}", app.trim()),
                ("set_volume", Some(level)) => tr!("Set the volume to {}%", level),
                ("set_brightness", Some(level)) => tr!("Set the brightness to {}%", level),
                _ => tr!("Change the computer: {}", action.replace('_', " ")),
            }
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let action = string(NAME, args, "action")?;
    let percent = || {
        args.get("percent")
            .and_then(Value::as_u64)
            .map(|level| level.min(100) as u8)
            .ok_or_else(|| bad("give `percent` from 0 to 100"))
    };
    let said = match action {
        "volume_up" => format!("The volume is at {}%.", system::set_volume(Level::Up)?),
        "volume_down" => format!("The volume is at {}%.", system::set_volume(Level::Down)?),
        "set_volume" => format!(
            "The volume is at {}%.",
            system::set_volume(Level::Set(percent()?))?
        ),
        "mute" => {
            system::set_muted(true)?;
            "The sound is muted.".to_owned()
        }
        "unmute" => {
            system::set_muted(false)?;
            "The sound is on.".to_owned()
        }
        "brightness_up" => format!(
            "The brightness is at {}%.",
            system::set_brightness(Level::Up)?
        ),
        "brightness_down" => format!(
            "The brightness is at {}%.",
            system::set_brightness(Level::Down)?
        ),
        "set_brightness" => format!(
            "The brightness is at {}%.",
            system::set_brightness(Level::Set(percent()?))?
        ),
        "minimize" => format!(
            "Minimized {}.",
            system::change_window(WindowAction::Minimize)?
        ),
        "maximize" => format!(
            "Maximized {}.",
            system::change_window(WindowAction::Maximize)?
        ),
        "restore" => format!(
            "Restored {}.",
            system::change_window(WindowAction::Restore)?
        ),
        "snap_left" | "snap_right" => {
            let (action, arrow, side) = if action == "snap_left" {
                (WindowAction::SnapLeft, Key::LeftArrow, "left")
            } else {
                (WindowAction::SnapRight, Key::RightArrow, "right")
            };
            let name = system::change_window(action)?;
            context.desktop.press_combo(&[Key::Meta, arrow])?;
            format!("Snapped {name} to the {side}.")
        }
        "switch_to" => {
            let app = string(NAME, args, "app")?;
            format!("Switched to {}.", system::switch_to(app)?)
        }
        other => return Err(bad(&format!("unknown action {other:?}"))),
    };
    let mut output = ToolOutput::text(said);
    output.settled = true;
    Ok(output)
}

fn bad(detail: &str) -> AgentError {
    AgentError::BadArguments {
        tool: NAME.to_owned(),
        detail: detail.to_owned(),
    }
}
