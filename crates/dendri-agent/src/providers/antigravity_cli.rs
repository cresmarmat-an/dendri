/*!
    Google Antigravity CLI (`agy`). Models come from `agy models`.

    The CLI reads MCP servers from its own config files, so Dendri adds its entry
    itself: to the workspace config in Dendri's own folder, where the CLI runs,
    and to the user's global config, keeping every other server and copying
    the file aside before the first change. In autonomous control mode Dendri passes
    `--dangerously-skip-permissions`, because print mode cannot answer the CLI's
    own prompts; in ask mode it does not, and Dendri's gate still asks per action.
*/

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::cli;
use crate::executor::Executor;
use crate::mcp_config::{self, Installed};
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::{AgentSettings, ControlMode};
use crate::AgentError;

const ID: &str = "antigravity-cli";
const PROGRAM: &str = "agy";
const INSTALL_HINT: &str =
    "Install the Antigravity CLI and sign in with `agy`, or set its path in Settings > Models.";
/// The official install page, opened by the app's Install button.
const INSTALL_PAGE: &str = "https://antigravity.google/docs/cli/install";
/// The Antigravity CLI signs in the first time it runs.
const SIGN_IN_ARGS: &[&str] = &[];
/// The name the CLI knows Dendri's tools by.
const SERVER_NAME: &str = "dendri";
/// The CLI's config folders, under the home folder and under the folder it runs in.
const GLOBAL_CONFIG: [&str; 3] = [".gemini", "config", "mcp_config.json"];
const WORKSPACE_CONFIG: [&str; 2] = [".agents", "mcp_config.json"];

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| vec![Arc::new(AntigravityCli::new(context)) as Arc<dyn Provider>],
    }
}

struct AntigravityCli {
    settings: AgentSettings,
    runtime: PathBuf,
    bridge: PathBuf,
    executor: Executor,
}

impl AntigravityCli {
    fn new(context: &ProviderContext) -> Self {
        Self {
            settings: context.settings.clone(),
            runtime: context.paths.runtime_dir(),
            bridge: context.bridge_program.clone(),
            executor: context.executor.clone(),
        }
    }

    fn program(&self) -> Result<PathBuf, AgentError> {
        cli::resolve(&self.settings, ID, PROGRAM)
    }

    /// Adds Dendri's tools to both of the CLI's configs; returns the files it changed.
    fn connect_tools(&self) -> Result<Vec<PathBuf>, AgentError> {
        let mut changed = Vec::new();
        for path in self.config_files() {
            if let Installed::Written { backup } =
                mcp_config::install(&path, SERVER_NAME, &self.bridge)?
            {
                tracing::info!(config = %path.display(), ?backup, "added Dendri to the Antigravity CLI's MCP config");
                changed.push(path);
            }
        }
        Ok(changed)
    }

    fn config_files(&self) -> Vec<PathBuf> {
        let workspace = WORKSPACE_CONFIG
            .iter()
            .fold(self.runtime.clone(), |path, part| path.join(part));
        let global = std::env::home_dir().map(|home| {
            GLOBAL_CONFIG
                .iter()
                .fold(home, |path, part| path.join(part))
        });
        std::iter::once(workspace).chain(global).collect()
    }
}

#[async_trait]
impl Provider for AntigravityCli {
    fn id(&self) -> String {
        ID.to_owned()
    }

    fn name(&self) -> String {
        "Gemini (Antigravity CLI)".to_owned()
    }

    async fn status(&self) -> ProviderStatus {
        let program = match self.program() {
            Ok(program) => program,
            Err(_) => {
                return ProviderStatus::Missing {
                    detail: INSTALL_HINT.to_owned(),
                }
            }
        };
        match self.connect_tools() {
            Ok(_) => ProviderStatus::Ready {
                detail: format!("{}, connected to Dendri's tools", program.display()),
            },
            Err(error) => ProviderStatus::NeedsSetup {
                detail: format!(
                    "Dendri could not add its tools to the CLI's MCP config ({error}). Add a server named \"{SERVER_NAME}\" with command \"{}\" to {}.",
                    self.bridge.display(),
                    GLOBAL_CONFIG.join("/") + " in your home folder",
                ),
            },
        }
    }

    fn help(&self) -> ProviderHelp {
        ProviderHelp {
            install_page: Some(INSTALL_PAGE.to_owned()),
            sign_in: self.program().ok().map(|program| SignIn {
                program,
                args: SIGN_IN_ARGS.iter().map(|arg| (*arg).to_owned()).collect(),
            }),
        }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let output = cli::output(
            cli::command(&program, &["models"], &self.runtime),
            &program,
            None,
        )
        .await?;
        let models = parse_models(&output);
        if models.is_empty() {
            return Err(AgentError::ModelList {
                source_name: PROGRAM.into(),
                detail: "the CLI listed no models".into(),
            });
        }
        Ok(models)
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        if let Err(error) = self.connect_tools() {
            let note = format!("Dendri could not add its tools to the Antigravity CLI: {error}");
            let _ = request.events.send(RunEvent::Note(note));
        }
        let prompt = format!(
            "{}\n\nRequest:\n{}",
            system_prompt(&self.settings.custom_instructions),
            request.prompt
        );
        let mut args = vec!["--model", request.model.as_str(), "--output-format", "text"];
        if request.mode == ControlMode::Autonomous {
            args.push("--dangerously-skip-permissions");
        }
        args.extend(["-p", prompt.as_str()]);
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut reply = String::new();
        let streamed = cli::stream_lines(
            cli::command(&program, &args, &self.runtime),
            &program,
            "",
            &request.cancel,
            |line| {
                let _ = request.events.send(RunEvent::Text(format!("{line}\n")));
                reply.push_str(line);
                reply.push('\n');
            },
        )
        .await;
        forward.abort();
        streamed?;
        Ok(reply.trim_end().to_owned())
    }
}

/**
    Reads `agy models` output: one model per line, its id first, optionally
    after a list marker, with an optional label after it.
*/
fn parse_models(output: &str) -> Vec<ModelInfo> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.ends_with(':'))
        .filter_map(|line| {
            let line = line.trim_start_matches(['-', '*', ' ']);
            let (id, label) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let valid = !id.is_empty()
                && id
                    .chars()
                    .all(|char| char.is_ascii_alphanumeric() || "-._/:".contains(char));
            valid.then(|| ModelInfo {
                id: id.to_owned(),
                label: if label.trim().is_empty() {
                    id.to_owned()
                } else {
                    label.trim().to_owned()
                },
                description: String::new(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_listing_styles_parse() {
        let output = "Available models:\n- gemini-x-flash Gemini X Flash\n  gemini-x-pro\n\n";
        let models = parse_models(output);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-x-flash");
        assert_eq!(models[0].label, "Gemini X Flash");
        assert_eq!(models[1].label, "gemini-x-pro");
    }
}
