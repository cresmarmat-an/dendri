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
    let paths = match AppPaths::resolve() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("dendri-bridge: {error}");
            return ExitCode::FAILURE;
        }
    };
    match dendri_agent::bridge::run_stdio(&paths.bridge_file()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dendri-bridge: {error}");
            ExitCode::FAILURE
        }
    }
}
