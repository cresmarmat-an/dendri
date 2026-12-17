/*!
    MCP server on stdio that CLI agents start to reach Axon's computer tools.
    It only forwards calls; Axon itself decides whether each one may run.
    Stdout carries the protocol, so errors go to stderr.
*/

use std::process::ExitCode;

use axon_core::AppPaths;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let paths = match AppPaths::resolve() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("axon-bridge: {error}");
            return ExitCode::FAILURE;
        }
    };
    match axon_agent::bridge::run_stdio(&paths.bridge_file()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("axon-bridge: {error}");
            ExitCode::FAILURE
        }
    }
}
