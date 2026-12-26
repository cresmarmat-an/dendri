/*!
    Lets CLI agents use Dendri's tools.

    Dendri runs a small server on 127.0.0.1 and writes its port and a random token
    to `bridge.json` in its data folder. CLIs start `dendri-bridge`, an MCP server
    on stdio, which reads that file, named on its command line and forwards each tool call to Dendri, where the
    permission gate and the capture shield apply as for any other call.
*/

mod command;
mod protocol;
mod server;
mod stdio;

pub use command::{
    bridge_file_argument, write_mcp_config, BridgeCommand, BRIDGE_FILE_ENV, BRIDGE_FILE_FLAG,
};
pub use server::BridgeServer;
pub use stdio::run_stdio;

/// MCP server name the CLIs know Dendri's tools by; tool names become `mcp__dendri__<tool>`.
pub const SERVER_NAME: &str = "dendri";
