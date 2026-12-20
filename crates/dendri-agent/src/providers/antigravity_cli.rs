/*!
    Google Antigravity CLI (`agy`). Models come from `agy models`.

    The CLI reads MCP servers from its own config files, so Dendri adds its entry
    itself: to the workspace config in Dendri's own folder, where the CLI runs,
    and to the user's global config, keeping every other server and copying
    the file aside before the first change.

    The CLI asks before every MCP tool it has no rule for, and a headless run
    cannot ask, so it skips the tool and still exits cleanly. Dendri therefore
    adds one allow rule for its own server to the CLI's permission settings: it covers
    Dendri's own tools only, and Dendri's own gate still asks before each action
    in ask mode. The CLI's other tools, such as its shell, keep their own rules.

    The request goes in on stdin as one stream-json event and the reply comes
    back as stream-json events, because plain print mode can drop its output
    when stdout is a pipe.
*/

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::cli;
use crate::executor::Executor;
use crate::mcp_config::{self, Installed};
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::AgentSettings;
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
/// The CLI's own settings, under the home folder, where its permission rules live.
const PERMISSION_SETTINGS: [&str; 3] = [".gemini", "antigravity-cli", "settings.json"];
/// Lets the CLI call every Dendri tool without its own prompt; Dendri's gate still asks.
const ALLOW_DENDRI: &str = "mcp(dendri/*)";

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
        if let Some(settings) = home_path(&PERMISSION_SETTINGS) {
            if let Installed::Written { backup } = mcp_config::allow(&settings, ALLOW_DENDRI)? {
                tracing::info!(settings = %settings.display(), ?backup, "let the Antigravity CLI call Dendri's tools");
                changed.push(settings);
            }
        }
        Ok(changed)
    }

    fn config_files(&self) -> Vec<PathBuf> {
        let workspace = WORKSPACE_CONFIG
            .iter()
            .fold(self.runtime.clone(), |path, part| path.join(part));
        let global = home_path(&GLOBAL_CONFIG);
        std::iter::once(workspace).chain(global).collect()
    }
}

/// A file under the user's home folder.
fn home_path(parts: &[&str]) -> Option<PathBuf> {
    std::env::home_dir().map(|home| parts.iter().fold(home, |path, part| path.join(part)))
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
            reports_usage: false,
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
            system_prompt(&self.settings.custom_instructions, &request.memory),
            request.prompt
        );
        let mut input = json!({ "event": "user", "message": { "content": prompt } }).to_string();
        input.push('\n');
        let args = [
            "--model",
            request.model.as_str(),
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ];
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut stream = Stream::default();
        let session = cli::Session {
            input: &input,
            keep_input_open: true,
        };
        let streamed = cli::stream_session(
            cli::command(&program, &args, &self.runtime),
            &program,
            session,
            &request.cancel,
            |line| stream.line(line, &request),
        )
        .await;
        forward.abort();
        let Stream { reply, failure, .. } = stream;
        cli::settle(&program, &request.events, streamed, failure, reply)
    }
}

/// What a run has streamed back so far.
#[derive(Default)]
struct Stream {
    reply: String,
    failure: Option<String>,
}

impl Stream {
    /** Reads one stream-json event. The `result` event ends the turn, so stdin
    closes after it and the CLI exits. */
    fn line(&mut self, line: &str, request: &RunRequest) -> cli::Flow {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            return cli::Flow::Continue;
        };
        let kind = event
            .get("event")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let body = payload(&event, kind);
        match kind {
            "init" => {
                if let Some(model) = body.get("model").and_then(Value::as_str) {
                    let _ = request
                        .events
                        .send(RunEvent::Note(format!("Using {model}")));
                }
                cli::Flow::Continue
            }
            "step_update" => {
                let text = body.get("text_delta").and_then(Value::as_str);
                let speaking =
                    body.get("step_type").and_then(Value::as_str) == Some("agent_response");
                if let Some(text) = text.filter(|text| speaking && !text.is_empty()) {
                    let _ = request.events.send(RunEvent::Text(text.to_owned()));
                    self.reply.push_str(text);
                }
                cli::Flow::Continue
            }
            "result" => {
                self.result(body);
                cli::Flow::EndInput
            }
            _ => cli::Flow::Continue,
        }
    }

    fn result(&mut self, body: &Value) {
        let error = body.get("error").filter(|error| match error {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            _ => true,
        });
        let status = body
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if error.is_some() || status.contains("error") || status.contains("fail") {
            let detail = error
                .map(|error| match error {
                    Value::String(text) => text.clone(),
                    other => other
                        .get("message")
                        .and_then(Value::as_str)
                        .map_or_else(|| other.to_string(), str::to_owned),
                })
                .unwrap_or_else(|| format!("the run ended with status \"{status}\""));
            self.failure = Some(detail);
            return;
        }
        // Nothing streamed, so the final answer is the reply.
        if self.reply.trim().is_empty() {
            if let Some(response) = body.get("response").and_then(Value::as_str) {
                self.reply = response.to_owned();
            }
        }
    }
}

/// An event's fields, wherever this version of the CLI puts them.
fn payload<'a>(event: &'a Value, kind: &str) -> &'a Value {
    ["payload", kind, "data"]
        .into_iter()
        .find_map(|key| event.get(key).filter(|value| value.is_object()))
        .unwrap_or(event)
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

    fn request() -> (RunRequest, tokio::sync::mpsc::UnboundedReceiver<RunEvent>) {
        let (events, received) = tokio::sync::mpsc::unbounded_channel();
        let request = RunRequest {
            prompt: String::new(),
            memory: String::new(),
            model: String::new(),
            mode: crate::settings::ControlMode::Ask,
            events,
            cancel: tokio_util::sync::CancellationToken::new(),
        };
        (request, received)
    }

    #[test]
    fn streamed_text_becomes_the_reply_and_the_result_ends_input() {
        let (request, mut received) = request();
        let mut stream = Stream::default();
        let lines = [
            r#"{"event":"init","model":"gemini-x"}"#,
            r#"{"event":"step_update","step_type":"user_input","text_delta":"echo"}"#,
            r#"{"event":"step_update","payload":{"step_type":"agent_response","state":"ACTIVE","text_delta":"Opening "}}"#,
            r#"{"event":"step_update","step_type":"agent_response","text_delta":"Notepad"}"#,
        ];
        for line in lines {
            assert_eq!(stream.line(line, &request), cli::Flow::Continue);
        }
        let end = stream.line(
            r#"{"event":"result","status":"success","response":"x"}"#,
            &request,
        );
        assert_eq!(end, cli::Flow::EndInput);
        assert_eq!(stream.reply, "Opening Notepad");
        assert!(stream.failure.is_none());
        assert!(matches!(received.try_recv(), Ok(RunEvent::Note(_))));
    }

    #[test]
    fn a_result_error_is_a_failure_and_a_bare_response_is_the_reply() {
        let (request, _received) = request();
        let mut failed = Stream::default();
        failed.line(
            r#"{"event":"result","error":{"message":"authentication required"}}"#,
            &request,
        );
        assert_eq!(failed.failure.as_deref(), Some("authentication required"));
        let mut quiet = Stream::default();
        quiet.line(
            r#"{"event":"result","status":"success","error":null,"response":"Done"}"#,
            &request,
        );
        assert_eq!(quiet.reply, "Done");
        assert!(quiet.failure.is_none());
    }

    #[test]
    fn the_allow_rule_covers_dendri_tools_only() {
        assert_eq!(ALLOW_DENDRI, format!("mcp({SERVER_NAME}/*)"));
    }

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
