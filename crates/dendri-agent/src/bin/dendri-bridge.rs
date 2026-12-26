// A window-less program: CLIs start it with piped stdio, so no console should ever flash up.
#![cfg_attr(windows, windows_subsystem = "windows")]

/*!
    MCP server on stdio that CLI agents start to reach Dendri's computer tools.
    It only forwards calls; Dendri itself decides whether each one may run.
    Stdout carries the protocol, so errors go to stderr.
*/

use std::process::ExitCode;

use dendri_core::AppPaths;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // Dendri names its bridge.json; without that, the usual place is looked up.
    let named = std::env::var_os(dendri_agent::bridge::BRIDGE_FILE_ENV);
    let bridge_file = match dendri_agent::bridge::bridge_file_argument(std::env::args_os(), named) {
        Some(file) => file,
        None => match AppPaths::resolve() {
            Ok(paths) => paths.bridge_file(),
            Err(error) => {
                eprintln!("dendri-bridge: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    match dendri_agent::bridge::run_stdio(&bridge_file).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dendri-bridge: {error}");
            ExitCode::FAILURE
        }
    }
}
