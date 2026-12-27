use dendri_core::tr;
use dendri_desktop::Key;
use serde_json::{json, Value};

use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

/// Named keys the model may use; single characters are typed as themselves.
const NAMED_KEYS: &[(&str, Key)] = &[
    ("ctrl", Key::Control),
    ("control", Key::Control),
    ("shift", Key::Shift),
    ("alt", Key::Alt),
    ("win", Key::Meta),
    ("meta", Key::Meta),
    ("cmd", Key::Meta),
    ("super", Key::Meta),
    ("enter", Key::Return),
    ("return", Key::Return),
    ("tab", Key::Tab),
    ("escape", Key::Escape),
    ("esc", Key::Escape),
    ("space", Key::Space),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("up", Key::UpArrow),
    ("down", Key::DownArrow),
    ("left", Key::LeftArrow),
    ("right", Key::RightArrow),
    ("capslock", Key::CapsLock),
    ("f1", Key::F1),
    ("f2", Key::F2),
    ("f3", Key::F3),
    ("f4", Key::F4),
    ("f5", Key::F5),
    ("f6", Key::F6),
    ("f7", Key::F7),
    ("f8", Key::F8),
    ("f9", Key::F9),
    ("f10", Key::F10),
    ("f11", Key::F11),
    ("f12", Key::F12),
];

pub fn register() -> ToolSpec {
    ToolSpec {
        name: "press_keys",
        description: "Press a key or shortcut, keys joined by +, for example \"enter\", \"ctrl+s\" or \"alt+tab\".",
        kind: ToolKind::Act,
        schema: || {
            let names: Vec<&str> = NAMED_KEYS.iter().map(|(name, _)| *name).collect();
            json!({
                "type": "object",
                "properties": {
                    "keys": {
                        "type": "string",
                        "description": format!("Keys joined by +. Named keys: {}. Any single character also works.", names.join(", "))
                    }
                },
                "required": ["keys"]
            })
        },
        summarize: |args| tr!("Press {}", args.get("keys").and_then(Value::as_str).unwrap_or("?")),
        mark: None,
        run,
    }
}

fn parse(combo: &str) -> Result<Vec<Key>, AgentError> {
    let bad = |detail: String| AgentError::BadArguments {
        tool: "press_keys".into(),
        detail,
    };
    combo
        .split('+')
        .map(|part| part.trim())
        .map(|part| {
            let lower = part.to_lowercase();
            if let Some((_, key)) = NAMED_KEYS.iter().find(|(name, _)| *name == lower) {
                return Ok(*key);
            }
            let mut chars = part.chars();
            match (chars.next(), chars.next()) {
                (Some(single), None) => Ok(Key::Unicode(single.to_ascii_lowercase())),
                _ => Err(bad(format!("unknown key `{part}`"))),
            }
        })
        .collect()
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let combo = string("press_keys", args, "keys")?;
    let keys = parse(combo)?;
    context.desktop.press_combo(&keys)?;
    Ok(ToolOutput::text(format!("Pressed {combo}.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_parse() {
        assert_eq!(
            parse("Ctrl+S").unwrap(),
            vec![Key::Control, Key::Unicode('s')]
        );
        assert_eq!(parse("enter").unwrap(), vec![Key::Return]);
        assert!(parse("ctrl+banana").is_err());
        assert!(parse("").is_err());
    }
}
