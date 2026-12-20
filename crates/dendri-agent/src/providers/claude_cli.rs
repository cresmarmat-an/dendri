/*!
    Claude Code CLI (`claude`). Models come from the CLI's own `initialize`
    control request, so the list is whatever the signed-in account offers. Runs
    use print mode with built-in tools switched off and only Dendri's MCP tools
    allowed, so the CLI can do nothing on the computer except through Dendri.
*/

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::bridge::SERVER_NAME;
use crate::cli::{self, LIST_TIMEOUT};
use crate::executor::Executor;
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::AgentSettings;
use crate::AgentError;

const ID: &str = "claude-cli";
const PROGRAM: &str = "claude";
const INSTALL_HINT: &str =
    "Install Claude Code and sign in with `claude`, or set its path in Settings > Models.";
/// The official install page, opened by the app's Install button.
const INSTALL_PAGE: &str = "https://code.claude.com/docs/en/setup";
/// Claude Code signs in the first time it runs.
const SIGN_IN_ARGS: &[&str] = &[];

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| vec![Arc::new(ClaudeCli::new(context)) as Arc<dyn Provider>],
    }
}

struct ClaudeCli {
    settings: AgentSettings,
    runtime: PathBuf,
    bridge: PathBuf,
    executor: Executor,
}

impl ClaudeCli {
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

    fn write_run_files(&self, memory: &str) -> Result<(PathBuf, PathBuf), AgentError> {
        std::fs::create_dir_all(&self.runtime)?;
        let mcp = self.runtime.join("claude-mcp.json");
        let config =
            json!({ "mcpServers": { SERVER_NAME: { "command": self.bridge, "args": [] } } });
        std::fs::write(&mcp, serde_json::to_vec_pretty(&config)?)?;
        let prompt = self.runtime.join("system-prompt.md");
        std::fs::write(
            &prompt,
            system_prompt(&self.settings.custom_instructions, memory),
        )?;
        Ok((mcp, prompt))
    }
}

#[async_trait]
impl Provider for ClaudeCli {
    fn id(&self) -> String {
        ID.to_owned()
    }

    fn name(&self) -> String {
        "Claude (Claude Code CLI)".to_owned()
    }

    async fn status(&self) -> ProviderStatus {
        match self.program() {
            Ok(path) => ProviderStatus::Ready {
                detail: path.display().to_string(),
            },
            Err(_) => ProviderStatus::Missing {
                detail: INSTALL_HINT.to_owned(),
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
        tokio::time::timeout(LIST_TIMEOUT, list_models(&program, &self.runtime))
            .await
            .map_err(|_| AgentError::ModelList {
                source_name: PROGRAM.into(),
                detail: "timed out".into(),
            })?
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        let (mcp, prompt_file) = self.write_run_files(&request.memory)?;
        let mcp_path = mcp.display().to_string();
        let prompt_path = prompt_file.display().to_string();
        let owned = run_args(&request.model, &mcp_path, &prompt_path);
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut reply = String::new();
        let mut failure = None;
        let mut words_streamed = false;
        let streamed = cli::stream_lines(
            cli::command(&program, &args, &self.runtime),
            &program,
            &request.prompt,
            &request.cancel,
            |line| {
                handle_line(
                    line,
                    &request,
                    &mut reply,
                    &mut failure,
                    &mut words_streamed,
                );
            },
        )
        .await;
        forward.abort();
        cli::settle(&program, &request.events, streamed, failure, reply)
    }
}

/** The arguments for one headless run. Dendri's own server is the only one, its
tools are allowed without the CLI's prompt (Dendri's gate still asks when its
settings say so), and the CLI's built-in tools are switched off. The reply
streams in word by word, so Dendri shows and speaks it as it is written. */
fn run_args(model: &str, mcp_config: &str, prompt_file: &str) -> Vec<String> {
    let allowed = format!("mcp__{SERVER_NAME}");
    [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--model",
        model,
        "--strict-mcp-config",
        "--mcp-config",
        mcp_config,
        "--allowedTools",
        &allowed,
        "--tools",
        "",
        "--append-system-prompt-file",
        prompt_file,
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

/** Handles one line of the CLI's output. Words arrive twice: as they are
written, and again in the whole message once it is done. `words_streamed`
records that the first kind came, so the whole message is not said twice. */
fn handle_line(
    line: &str,
    request: &RunRequest,
    reply: &mut String,
    failure: &mut Option<String>,
    words_streamed: &mut bool,
) {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return;
    };
    match event.get("type").and_then(Value::as_str) {
        Some("stream_event") => {
            let delta = event.pointer("/event/delta");
            let is_text = delta
                .and_then(|delta| delta.get("type"))
                .and_then(Value::as_str)
                == Some("text_delta");
            if let Some(text) = delta
                .filter(|_| is_text)
                .and_then(|delta| delta.get("text"))
                .and_then(Value::as_str)
            {
                *words_streamed = true;
                let _ = request.events.send(RunEvent::Text(text.to_owned()));
                reply.push_str(text);
            }
        }
        Some("assistant") if *words_streamed => {}
        Some("system") if event.get("subtype").and_then(Value::as_str) == Some("init") => {
            if let Some(model) = event.get("model").and_then(Value::as_str) {
                let _ = request
                    .events
                    .send(RunEvent::Note(format!("Using {model}")));
            }
        }
        Some("assistant") => {
            let blocks = event.pointer("/message/content").and_then(Value::as_array);
            for text in blocks.into_iter().flatten().filter_map(|block| {
                (block.get("type").and_then(Value::as_str) == Some("text"))
                    .then(|| block.get("text").and_then(Value::as_str))
                    .flatten()
            }) {
                let _ = request.events.send(RunEvent::Text(text.to_owned()));
                if !reply.is_empty() {
                    reply.push_str("\n\n");
                }
                reply.push_str(text);
            }
        }
        Some("result") => {
            if event.get("is_error").and_then(Value::as_bool) == Some(true) {
                let detail = event
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or("the run failed");
                *failure = Some(detail.to_owned());
            } else if let Some(result) = event.get("result").and_then(Value::as_str) {
                *reply = result.to_owned();
            }
        }
        _ => {}
    }
}

async fn list_models(program: &Path, working_dir: &Path) -> Result<Vec<ModelInfo>, AgentError> {
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--strict-mcp-config",
    ];
    let mut child = cli::command(program, &args, working_dir)
        .spawn()
        .map_err(|error| cli::failure(program, error.to_string()))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| cli::failure(program, "no stdin"))?;
    let request = json!({ "type": "control_request", "request_id": "dendri-models", "request": { "subtype": "initialize" } });
    stdin.write_all(format!("{request}\n").as_bytes()).await?;
    stdin.flush().await?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| cli::failure(program, "no stdout"))?;
    let mut lines = BufReader::new(stdout).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if event.get("type").and_then(Value::as_str) != Some("control_response") {
            continue;
        }
        drop(stdin);
        let _ = child.kill().await;
        return parse_models(&event);
    }
    Err(AgentError::ModelList {
        source_name: PROGRAM.into(),
        detail: "the CLI exited without listing models; run `claude` once to sign in".into(),
    })
}

fn parse_models(event: &Value) -> Result<Vec<ModelInfo>, AgentError> {
    let list = event
        .pointer("/response/response/models")
        .and_then(Value::as_array)
        .ok_or_else(|| AgentError::ModelList {
            source_name: PROGRAM.into(),
            detail: "no models in the reply".into(),
        })?;
    Ok(list
        .iter()
        .filter_map(|model| {
            let id = model.get("value").and_then(Value::as_str)?.to_owned();
            let label = model
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let description = model
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Some(ModelInfo {
                id,
                label,
                description,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ControlMode;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn words_stream_in_once() {
        let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
        let request = RunRequest {
            prompt: String::new(),
            memory: String::new(),
            model: String::new(),
            mode: ControlMode::default(),
            events,
            cancel: CancellationToken::new(),
        };
        let (mut reply, mut failure, mut streamed) = (String::new(), None, false);
        let lines = [
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Opening "}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Notepad."}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Opening Notepad."}]}}"#,
        ];
        for line in lines {
            handle_line(line, &request, &mut reply, &mut failure, &mut streamed);
        }
        let mut said = Vec::new();
        while let Ok(event) = received.try_recv() {
            if let RunEvent::Text(text) = event {
                said.push(text);
            }
        }
        assert_eq!(said, ["Opening ", "Notepad."]);
        assert_eq!(reply, "Opening Notepad.");
        assert!(failure.is_none());
    }

    #[test]
    fn whole_messages_still_speak_without_streaming() {
        let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
        let request = RunRequest {
            prompt: String::new(),
            memory: String::new(),
            model: String::new(),
            mode: ControlMode::default(),
            events,
            cancel: CancellationToken::new(),
        };
        let (mut reply, mut failure, mut streamed) = (String::new(), None, false);
        let line = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done."}]}}"#;
        handle_line(line, &request, &mut reply, &mut failure, &mut streamed);
        assert!(matches!(received.try_recv(), Ok(RunEvent::Text(text)) if text == "Done."));
        assert_eq!(reply, "Done.");
    }

    #[test]
    fn models_come_from_the_initialize_reply() {
        let event = json!({ "type": "control_response", "response": { "response": { "models": [
            { "value": "alpha", "displayName": "Alpha", "description": "fast" },
            { "value": "beta" },
            { "displayName": "no id" }
        ] } } });
        let models = parse_models(&event).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(
            models[0],
            ModelInfo {
                id: "alpha".into(),
                label: "Alpha".into(),
                description: "fast".into()
            }
        );
        assert_eq!(models[1].label, "beta");
    }

    #[test]
    fn dendri_tools_are_allowed_and_builtin_tools_are_off() {
        let args = run_args("claude-x", "mcp.json", "prompt.md");
        let after = |flag: &str| {
            let at = args.iter().position(|arg| arg == flag).unwrap();
            args[at + 1].clone()
        };
        assert_eq!(after("--allowedTools"), "mcp__dendri");
        assert_eq!(after("--tools"), "");
        assert_eq!(after("--mcp-config"), "mcp.json");
        assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert!(!args.iter().any(|arg| arg.contains("dangerously")));
    }

    #[test]
    fn missing_model_list_is_an_error() {
        assert!(parse_models(&json!({ "type": "control_response" })).is_err());
    }
}
