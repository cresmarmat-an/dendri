/*!
    How a CLI starts `dendri-bridge`: the program and the arguments that point
    it at the `bridge.json` the running Dendri wrote. Every CLI config Dendri
    writes takes the command from here, so all of them stay the same.
*/

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The argument that names the `bridge.json` to read, followed by its path.
pub const BRIDGE_FILE_FLAG: &str = "--bridge-file";

/// The program a CLI runs for Dendri's tools, and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl BridgeCommand {
    /** Runs `program` with the path of `bridge_file` given outright, so the
    bridge finds Dendri even when it runs in another context than Dendri, such
    as outside the Store copy's package. */
    pub fn new(program: PathBuf, bridge_file: &Path) -> Self {
        Self {
            program,
            args: vec![
                BRIDGE_FILE_FLAG.to_owned(),
                bridge_file.display().to_string(),
            ],
        }
    }

    /// The entry for an `mcpServers` map, as Claude Code and Antigravity read it.
    pub fn mcp_server(&self) -> Value {
        json!({ "command": self.program, "args": self.args })
    }

    /** Codex's `-c` overrides for a server named `name`. Each value is written
    as a quoted TOML string or array, so backslashes and spaces in a Windows
    path reach Codex unchanged. */
    pub fn codex_overrides(&self, name: &str) -> [String; 2] {
        let program = Value::String(self.program.display().to_string());
        let args = Value::from(self.args.clone());
        [
            format!("mcp_servers.{name}.command={program}"),
            format!("mcp_servers.{name}.args={args}"),
        ]
    }
}

/// Writes an MCP config that lists only Dendri's server named `name`.
pub fn write_mcp_config(path: &Path, name: &str, command: &BridgeCommand) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let config = json!({ "mcpServers": { name: command.mcp_server() } });
    std::fs::write(path, serde_json::to_vec_pretty(&config)?)
}

/// The `bridge.json` named on the command line, if `--bridge-file` is there.
pub fn bridge_file_argument(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == BRIDGE_FILE_FLAG {
            return args.next().map(PathBuf::from);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_names_the_bridge_file() {
        let command = BridgeCommand::new(
            PathBuf::from("C:/Dendri/dendri-bridge.exe"),
            Path::new("C:/Data/bridge.json"),
        );
        assert_eq!(command.args, ["--bridge-file", "C:/Data/bridge.json"]);
        assert_eq!(
            command.mcp_server(),
            json!({ "command": "C:/Dendri/dendri-bridge.exe", "args": ["--bridge-file", "C:/Data/bridge.json"] })
        );
    }

    #[test]
    fn codex_gets_quoted_values() {
        let command = BridgeCommand::new(
            PathBuf::from(r"C:\Program Files\Dendri\dendri-bridge.exe"),
            Path::new(r"C:\Users\O'Neil\bridge.json"),
        );
        let [program, args] = command.codex_overrides("dendri");
        assert_eq!(
            program,
            r#"mcp_servers.dendri.command="C:\\Program Files\\Dendri\\dendri-bridge.exe""#
        );
        assert_eq!(
            args,
            r#"mcp_servers.dendri.args=["--bridge-file","C:\\Users\\O'Neil\\bridge.json"]"#
        );
    }

    #[test]
    fn the_config_lists_only_dendri() {
        let dir = std::env::temp_dir().join(format!("dendri-mcp-{}", std::process::id()));
        let path = dir.join("mcp.json");
        let command = BridgeCommand::new(PathBuf::from("bridge"), Path::new("b.json"));
        write_mcp_config(&path, "dendri", &command).unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written, json!({ "mcpServers": { "dendri": command.mcp_server() } }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bridge_reads_the_file_it_is_given() {
        let args = ["dendri-bridge", "--bridge-file", "D:/x/bridge.json"].map(OsString::from);
        assert_eq!(
            bridge_file_argument(args),
            Some(PathBuf::from("D:/x/bridge.json"))
        );
        assert_eq!(bridge_file_argument([OsString::from("dendri-bridge")]), None);
        assert_eq!(
            bridge_file_argument(["dendri-bridge", "--bridge-file"].map(OsString::from)),
            None
        );
    }
}
