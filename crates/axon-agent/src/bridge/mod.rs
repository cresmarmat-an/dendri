/*!
    Lets CLI agents use Axon's tools.

    Axon runs a small server on 127.0.0.1 and writes its port and a random token
    to `bridge.json` in its data folder. CLIs start `axon-bridge`, an MCP server
    on stdio, which reads that file and forwards each tool call to Axon, where the
    permission gate and the capture shield apply as for any other call.
*/

mod protocol;
mod server;
mod stdio;

pub use server::BridgeServer;
pub use stdio::run_stdio;

/// MCP server name the CLIs know Axon's tools by; tool names become `mcp__axon__<tool>`.
pub const SERVER_NAME: &str = "axon";
