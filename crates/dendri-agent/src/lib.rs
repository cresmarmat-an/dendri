/*!
    Dendri's brains: model providers (CLIs and your own API keys), the computer
    tools the model can call, the permission gate in front of them, and the MCP
    bridge that lets CLI agents reach those tools.

    Providers, API formats and tools are catalogs. Each lives in one file under
    `providers/`, `api_formats/` or `tools/`; the build script lists them, so a
    new one is a new file and nothing else.
*/

pub mod api;
pub mod archive;
pub mod bridge;
mod cli;
pub mod drawing;
mod error;
pub mod executor;
pub mod files;
pub mod history;
mod injection;
pub mod keys;
pub mod mark;
mod mcp_config;
pub mod memory;
pub mod past;
pub mod plans;
pub mod profiles;
mod prompt;
pub mod provider;
pub mod quick;
mod refusal;
pub mod settings;
pub mod tool;
pub mod usage;

mod provider_catalog {
    include!(concat!(env!("OUT_DIR"), "/providers.rs"));
}
mod api_format_catalog {
    include!(concat!(env!("OUT_DIR"), "/api_formats.rs"));
}
mod tool_catalog {
    include!(concat!(env!("OUT_DIR"), "/tools.rs"));
}

pub use error::AgentError;
pub use executor::{Approval, ApprovalRequest, Executor, Stores};
pub use history::{History, SummaryJob};
pub use mark::{Mark, MarkStage};
pub use memory::Memory;
pub use provider::{
    build_providers, Glimpse, ModelInfo, Provider, ProviderContext, ProviderHelp, ProviderStatus,
    RunEvent, RunRequest, SignIn,
};
pub use settings::{
    ActionRule, AgentSettings, ByokProfile, CliOutput, ControlMode, ControlSettings, CustomCli,
    LocalServer, Thinking,
};
pub use tool::{ToolKind, ToolOutput, ToolSpec};
pub use usage::{Usage, UsageReading, UsageSource, UsageState};

/// Every API format Dendri can talk to with your own key.
pub fn api_formats() -> Vec<api::ApiFormatEntry> {
    api_format_catalog::all()
}

/// Every computer tool the model can call.
pub fn tools() -> Vec<ToolSpec> {
    tool_catalog::all()
}
