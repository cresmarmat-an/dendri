/*!
    Any other command-line program, set up by the user in Settings > API keys
    with its program, arguments and output format. Each one becomes a provider.
    The request, with Dendri's instructions, goes in on stdin, and the reply
    comes back on stdout as plain text or as JSON lines. A program that takes an
    MCP config can use the computer when its arguments include `{mcp_config}`.
*/

use dendri_core::tr;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::bridge::{write_mcp_config, BridgeCommand, SERVER_NAME};
use crate::cli;
use crate::executor::Executor;
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest,
};
use crate::settings::{AgentSettings, CliOutput, CustomCli};
use crate::AgentError;

/// Prefix of every custom program's provider id; the profile id follows it.
pub const ID_PREFIX: &str = "cli:";
/// Replaced in the arguments by the chosen model.
const MODEL: &str = "{model}";
/// Replaced in the arguments by the path of an MCP config naming Dendri's tools.
const MCP_CONFIG: &str = "{mcp_config}";

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| {
            context
                .settings
                .custom_clis
                .iter()
                .map(|profile| Arc::new(Custom::new(context, profile)) as Arc<dyn Provider>)
                .collect()
        },
    }
}

struct Custom {
    profile: CustomCli,
    settings: AgentSettings,
    runtime: PathBuf,
    bridge: BridgeCommand,
    executor: Executor,
}

impl Custom {
    fn new(context: &ProviderContext, profile: &CustomCli) -> Self {
        Self {
            profile: profile.clone(),
            settings: context.settings.clone(),
            runtime: context.paths.runtime_dir(),
            bridge: context.bridge.clone(),
            executor: context.executor.clone(),
        }
    }

    fn program(&self) -> Result<PathBuf, AgentError> {
        let program = self.profile.program.trim();
        if program.is_empty() {
            return Err(AgentError::CliMissing {
                name: self.profile.name.clone(),
            });
        }
        let path = PathBuf::from(program);
        if path.is_absolute() {
            return if path.exists() {
                Ok(path)
            } else {
                Err(AgentError::CliMissing {
                    name: program.to_owned(),
                })
            };
        }
        which::which(program).map_err(|_| AgentError::CliMissing {
            name: program.to_owned(),
        })
    }

    /// The run's arguments, with the model and the MCP config filled in.
    fn run_args(&self, model: &str) -> Result<Vec<String>, AgentError> {
        let needs_config = self.profile.args.iter().any(|arg| arg.contains(MCP_CONFIG));
        let config = self
            .runtime
            .join(format!("custom-{}-mcp.json", self.profile.id));
        if needs_config {
            write_mcp_config(&config, SERVER_NAME, &self.bridge)?;
        }
        Ok(fill(
            &self.profile.args,
            model,
            &config.display().to_string(),
        ))
    }
}

/// Fills `{model}` and `{mcp_config}` in each argument.
fn fill(args: &[String], model: &str, mcp_config: &str) -> Vec<String> {
    args.iter()
        .map(|arg| arg.replace(MODEL, model).replace(MCP_CONFIG, mcp_config))
        .collect()
}

/// The models a program printed, one per line, skipping blank lines.
fn parse_model_lines(output: &str) -> Vec<ModelInfo> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| ModelInfo {
            id: line.to_owned(),
            label: line.to_owned(),
            description: String::new(),
        })
        .collect()
}

/** One line of output as a piece of the reply. Plain text keeps every line;
JSON lines give the text at the pointer, and other lines are skipped. */
fn piece(output: &CliOutput, line: &str) -> Option<String> {
    match output {
        CliOutput::Text => Some(line.to_owned()),
        CliOutput::JsonLines { text_pointer } => serde_json::from_str::<Value>(line)
            .ok()?
            .pointer(text_pointer)?
            .as_str()
            .map(str::to_owned),
    }
}

#[async_trait]
impl Provider for Custom {
    fn id(&self) -> String {
        format!("{ID_PREFIX}{}", self.profile.id)
    }

    fn name(&self) -> String {
        self.profile.name.clone()
    }

    /// It reports no usage limits and has no install page or sign-in Dendri knows of.
    fn help(&self) -> ProviderHelp {
        ProviderHelp::default()
    }

    async fn status(&self) -> ProviderStatus {
        match self.program() {
            Ok(program) => ProviderStatus::Ready {
                detail: program.display().to_string(),
            },
            Err(error) => ProviderStatus::Missing {
                detail: tr!("{}. Check its program in Settings > API keys.", error),
            },
        }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AgentError> {
        let models_args: Vec<&str> = self
            .profile
            .models_args
            .iter()
            .map(String::as_str)
            .filter(|arg| !arg.trim().is_empty())
            .collect();
        if models_args.is_empty() {
            let typed: String = self.profile.models.join("\n");
            let models = parse_model_lines(&typed);
            if models.is_empty() {
                return Err(AgentError::ModelList {
                    source_name: self.profile.name.clone(),
                    detail: "type its model names, or the arguments that list them".into(),
                });
            }
            return Ok(models);
        }
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let output = cli::output(
            cli::command(&program, &models_args, &self.runtime),
            &program,
            None,
        )
        .await?;
        Ok(parse_model_lines(&output))
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let owned = self.run_args(&request.model)?;
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let prompt = format!(
            "{}\n\nRequest:\n{}",
            system_prompt(&self.settings.custom_instructions, &request.memory),
            request.prompt
        );
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut pieces: Vec<String> = Vec::new();
        let streamed = cli::stream_lines(
            cli::command(&program, &args, &self.runtime),
            &program,
            &prompt,
            &request.cancel,
            |line| {
                if let Some(text) = piece(&self.profile.output, line) {
                    if matches!(self.profile.output, CliOutput::JsonLines { .. }) {
                        let _ = request.events.send(RunEvent::Text(text.clone()));
                    }
                    pieces.push(text);
                }
            },
        )
        .await;
        forward.abort();
        let reply = match self.profile.output {
            CliOutput::Text => pieces.join("\n").trim().to_owned(),
            CliOutput::JsonLines { .. } => pieces.last().cloned().unwrap_or_default(),
        };
        if matches!(self.profile.output, CliOutput::Text) && !reply.is_empty() {
            let _ = request.events.send(RunEvent::Text(reply.clone()));
        }
        cli::settle(&program, &request.events, streamed, None, reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_in_every_argument() {
        let args = ["run", "--model={model}", "--mcp", "{mcp_config}"].map(String::from);
        assert_eq!(
            fill(&args, "m-1", "C:/x/mcp.json"),
            ["run", "--model=m-1", "--mcp", "C:/x/mcp.json"]
        );
    }

    #[test]
    fn model_lines_skip_blanks() {
        let models = parse_model_lines("a\n\n  b  \n");
        let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn json_lines_give_the_text_at_the_pointer() {
        let output = CliOutput::JsonLines {
            text_pointer: "/item/text".into(),
        };
        assert_eq!(
            piece(&output, r#"{"item":{"text":"hello"}}"#).as_deref(),
            Some("hello")
        );
        assert_eq!(piece(&output, r#"{"other":1}"#), None);
        assert_eq!(piece(&output, "not json"), None);
        assert_eq!(piece(&CliOutput::Text, "plain").as_deref(), Some("plain"));
    }
}
