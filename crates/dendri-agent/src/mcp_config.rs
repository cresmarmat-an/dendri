/*!
    Adds Dendri's MCP server to a CLI's own `mcpServers` JSON config, and a rule
    that lets the CLI call it, so the CLI can use the computer without the user
    editing anything. Only Dendri's entry is added or updated; every other server,
    rule and setting is kept as it was, and the original file is copied aside
    before the first change.
*/

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::bridge::BridgeCommand;
use crate::AgentError;

const SERVERS: &str = "mcpServers";
const PERMISSIONS: &str = "permissions";
const ALLOW: &str = "allow";

/// What `install` did to the config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// Dendri's entry was already there and current.
    AlreadyThere,
    /// The entry was written; `backup` holds the file as it was, if there was one.
    Written { backup: Option<PathBuf> },
}

/// Makes sure `path` lists the server `name` running `command`.
pub fn install(path: &Path, name: &str, command: &BridgeCommand) -> Result<Installed, AgentError> {
    update(path, |existing| merge(existing, name, command))
}

/// Makes sure `path` holds `rule` in its `permissions.allow` list.
pub fn allow(path: &Path, rule: &str) -> Result<Installed, AgentError> {
    update(path, |existing| merge_allow(existing, rule))
}

/// Rewrites `path` with what `merged` makes of it, backing up the old text first.
fn update(
    path: &Path,
    merged: impl FnOnce(Option<&str>) -> Result<Option<String>, AgentError>,
) -> Result<Installed, AgentError> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let Some(text) = merged(existing.as_deref())? else {
        return Ok(Installed::AlreadyThere);
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let backup = match &existing {
        Some(text) => Some(back_up(path, text)?),
        None => None,
    };
    write_whole(path, &text)?;
    Ok(Installed::Written { backup })
}

/// The file's JSON object, or a new one when the file is missing or empty.
fn root_object(existing: Option<&str>) -> Result<Value, AgentError> {
    let root = match existing.map(str::trim) {
        None | Some("") => Value::Object(Map::new()),
        Some(text) => serde_json::from_str::<Value>(text)?,
    };
    if root.is_object() {
        Ok(root)
    } else {
        Err(AgentError::Protocol(
            "the config is not a JSON object, so Dendri left it alone".into(),
        ))
    }
}

fn pretty(root: &Value) -> Result<String, AgentError> {
    let mut text = serde_json::to_string_pretty(root)?;
    text.push('\n');
    Ok(text)
}

/** The settings text with `rule` in `permissions.allow`, or `None` when it is
already there. Leaves `deny` and `ask` alone, since they are the user's call. */
pub fn merge_allow(existing: Option<&str>, rule: &str) -> Result<Option<String>, AgentError> {
    let mut root = root_object(existing)?;
    let Some(permissions) = root
        .as_object_mut()
        .map(|object| object.entry(PERMISSIONS).or_insert_with(|| json!({})))
        .and_then(Value::as_object_mut)
    else {
        return Err(AgentError::Protocol(format!(
            "\"{PERMISSIONS}\" in the settings is not an object, so Dendri left it alone"
        )));
    };
    let Some(allowed) = permissions
        .entry(ALLOW)
        .or_insert_with(|| json!([]))
        .as_array_mut()
    else {
        return Err(AgentError::Protocol(format!(
            "\"{PERMISSIONS}.{ALLOW}\" in the settings is not a list, so Dendri left it alone"
        )));
    };
    if allowed.iter().any(|entry| entry.as_str() == Some(rule)) {
        return Ok(None);
    }
    allowed.push(Value::String(rule.to_owned()));
    pretty(&root).map(Some)
}

/** The config text with Dendri's entry in it, or `None` when it is already
there. Refuses a file that is not a JSON object rather than replace it. */
pub fn merge(
    existing: Option<&str>,
    name: &str,
    command: &BridgeCommand,
) -> Result<Option<String>, AgentError> {
    let mut root = root_object(existing)?;
    let Some(object) = root.as_object_mut() else {
        return Err(AgentError::Protocol(
            "the MCP config is not a JSON object, so Dendri left it alone".into(),
        ));
    };
    let servers = object
        .entry(SERVERS)
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err(AgentError::Protocol(format!(
            "\"{SERVERS}\" in the MCP config is not an object, so Dendri left it alone"
        )));
    };
    let wanted = command.mcp_server();
    if servers.get(name) == Some(&wanted) {
        return Ok(None);
    }
    servers.insert(name.to_owned(), wanted);
    pretty(&root).map(Some)
}

/// Copies the current file next to itself under a name that says when and why.
fn back_up(path: &Path, text: &str) -> Result<PathBuf, AgentError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mcp_config.json".into());
    let backup = path.with_file_name(format!("{file_name}.before-dendri-{stamp}"));
    std::fs::write(&backup, text)?;
    Ok(backup)
}

/// Writes through a temporary file, so a crash never leaves half a config behind.
fn write_whole(path: &Path, text: &str) -> Result<(), AgentError> {
    let temporary = path.with_extension("dendri-tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        // The rename failed, so the temporary copy is only clutter.
        let _ = std::fs::remove_file(&temporary);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge() -> BridgeCommand {
        BridgeCommand::new(
            PathBuf::from("C:/Dendri/dendri-bridge.exe"),
            Path::new("C:/Data/bridge.json"),
        )
    }

    fn servers(text: &str) -> Map<String, Value> {
        let root: Value = serde_json::from_str(text).unwrap();
        root[SERVERS].as_object().unwrap().clone()
    }

    #[test]
    fn a_missing_file_gets_only_dendri() {
        let text = merge(None, "dendri", &bridge()).unwrap().unwrap();
        let servers = servers(&text);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers["dendri"]["command"], "C:/Dendri/dendri-bridge.exe");
        assert_eq!(servers["dendri"]["args"][1], "C:/Data/bridge.json");
    }

    #[test]
    fn other_servers_and_settings_are_kept() {
        let existing =
            r#"{"theme":"dark","mcpServers":{"files":{"command":"node","args":["x.js"]}}}"#;
        let text = merge(Some(existing), "dendri", &bridge()).unwrap().unwrap();
        let root: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(root["theme"], "dark");
        assert_eq!(root[SERVERS]["files"]["args"][0], "x.js");
        assert!(root[SERVERS].get("dendri").is_some());
    }

    #[test]
    fn a_current_entry_needs_no_write() {
        let first = merge(None, "dendri", &bridge()).unwrap().unwrap();
        assert_eq!(merge(Some(&first), "dendri", &bridge()).unwrap(), None);
    }

    #[test]
    fn a_moved_bridge_updates_the_entry() {
        let first = merge(None, "dendri", &bridge()).unwrap().unwrap();
        let moved = BridgeCommand::new(
            PathBuf::from("D:/Apps/dendri-bridge.exe"),
            Path::new("C:/Data/bridge.json"),
        );
        let text = merge(Some(&first), "dendri", &moved).unwrap().unwrap();
        assert_eq!(
            servers(&text)["dendri"]["command"],
            "D:/Apps/dendri-bridge.exe"
        );
    }

    #[test]
    fn broken_or_odd_files_are_left_alone() {
        assert!(merge(Some("{ not json"), "dendri", &bridge()).is_err());
        assert!(merge(Some("[1, 2]"), "dendri", &bridge()).is_err());
        assert!(merge(Some(r#"{"mcpServers": 3}"#), "dendri", &bridge()).is_err());
    }

    #[test]
    fn the_allow_rule_is_added_once_and_other_rules_kept() {
        let existing = r#"{"permissions":{"allow":["command(git)"],"deny":["mcp(dendri/click)"]}}"#;
        let text = merge_allow(Some(existing), "mcp(dendri/*)")
            .unwrap()
            .unwrap();
        let root: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(root[PERMISSIONS][ALLOW][0], "command(git)");
        assert_eq!(root[PERMISSIONS][ALLOW][1], "mcp(dendri/*)");
        assert_eq!(root[PERMISSIONS]["deny"][0], "mcp(dendri/click)");
        assert_eq!(merge_allow(Some(&text), "mcp(dendri/*)").unwrap(), None);
        let fresh = merge_allow(None, "mcp(dendri/*)").unwrap().unwrap();
        assert!(fresh.contains("mcp(dendri/*)"));
        assert!(merge_allow(Some(r#"{"permissions":{"allow":3}}"#), "x").is_err());
    }

    #[test]
    fn install_backs_up_once_and_then_leaves_the_file_alone() {
        let folder = std::env::temp_dir().join(format!("dendri-mcp-test-{}", std::process::id()));
        let path = folder.join("mcp_config.json");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&path, r#"{"mcpServers":{}}"#).unwrap();
        let first = install(&path, "dendri", &bridge()).unwrap();
        let Installed::Written {
            backup: Some(backup),
        } = first
        else {
            panic!("expected a write with a backup, got {first:?}");
        };
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            r#"{"mcpServers":{}}"#
        );
        assert_eq!(
            install(&path, "dendri", &bridge()).unwrap(),
            Installed::AlreadyThere
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
