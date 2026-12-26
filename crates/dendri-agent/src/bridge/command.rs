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

/// The environment variable that names the `bridge.json`, for CLIs given no arguments.
pub const BRIDGE_FILE_ENV: &str = "DENDRI_BRIDGE_FILE";

/// The program a CLI runs for Dendri's tools, and the `bridge.json` it reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCommand {
    pub program: PathBuf,
    pub bridge_file: PathBuf,
}

impl BridgeCommand {
    /** Runs `program` with the path of `bridge_file` given outright, so the
    bridge finds Dendri even when it runs in another context than Dendri, such
    as outside the Store copy's package. */
    pub fn new(program: PathBuf, bridge_file: &Path) -> Self {
        Self {
            program,
            bridge_file: bridge_file.to_path_buf(),
        }
    }

    pub fn args(&self) -> Vec<String> {
        vec![
            BRIDGE_FILE_FLAG.to_owned(),
            self.bridge_file.display().to_string(),
        ]
    }

    /// The entry for an `mcpServers` map, as Claude Code and Antigravity read it.
    pub fn mcp_server(&self) -> Value {
        json!({ "command": self.program, "args": self.args() })
    }

    /** Codex's `-c` overrides for a server named `name`. Codex reads each value
    as TOML and falls back to a plain string, and quotes do not survive the
    `.cmd` shim npm installs, so the paths go unquoted: the program as the
    command, and the bridge file through the environment instead of an
    argument list, which would need quotes. */
    pub fn codex_overrides(&self, name: &str) -> [String; 2] {
        [
            format!("mcp_servers.{name}.command={}", self.program.display()),
            format!(
                "mcp_servers.{name}.env.{BRIDGE_FILE_ENV}={}",
                self.bridge_file.display()
            ),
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

/** The `bridge.json` this bridge was pointed at: `--bridge-file` on the command
line, else the environment variable. */
pub fn bridge_file_argument(
    args: impl IntoIterator<Item = OsString>,
    env: Option<OsString>,
) -> Option<PathBuf> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == BRIDGE_FILE_FLAG {
            return args.next().map(PathBuf::from);
        }
    }
    env.filter(|value| !value.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command() -> BridgeCommand {
        BridgeCommand::new(
            PathBuf::from("C:/Dendri/dendri-bridge.exe"),
            Path::new("C:/Data/bridge.json"),
        )
    }

    #[test]
    fn the_command_names_the_bridge_file() {
        assert_eq!(command().args(), ["--bridge-file", "C:/Data/bridge.json"]);
        assert_eq!(
            command().mcp_server(),
            json!({ "command": "C:/Dendri/dendri-bridge.exe", "args": ["--bridge-file", "C:/Data/bridge.json"] })
        );
    }

    #[test]
    fn codex_gets_unquoted_values() {
        assert_eq!(
            command().codex_overrides("dendri"),
            [
                "mcp_servers.dendri.command=C:/Dendri/dendri-bridge.exe",
                "mcp_servers.dendri.env.DENDRI_BRIDGE_FILE=C:/Data/bridge.json",
            ]
        );
    }

    #[test]
    fn the_config_lists_only_dendri() {
        let dir = std::env::temp_dir().join(format!("dendri-mcp-{}", std::process::id()));
        let path = dir.join("mcp.json");
        write_mcp_config(&path, "dendri", &command()).unwrap();
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({ "mcpServers": { "dendri": command().mcp_server() } })
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bridge_reads_the_file_it_is_given() {
        let args = ["dendri-bridge", "--bridge-file", "D:/x/bridge.json"].map(OsString::from);
        let env = Some(OsString::from("E:/env/bridge.json"));
        assert_eq!(
            bridge_file_argument(args, env.clone()),
            Some(PathBuf::from("D:/x/bridge.json"))
        );
        assert_eq!(
            bridge_file_argument([OsString::from("dendri-bridge")], env),
            Some(PathBuf::from("E:/env/bridge.json"))
        );
        assert_eq!(
            bridge_file_argument([OsString::from("dendri-bridge")], None),
            None
        );
        assert_eq!(
            bridge_file_argument(["dendri-bridge", "--bridge-file"].map(OsString::from), None),
            None
        );
    }
}
