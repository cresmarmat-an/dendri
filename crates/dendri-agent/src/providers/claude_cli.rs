/*!
    Claude Code CLI (`claude`). Models come from the CLI's own `initialize`
    control request, so the list is whatever the signed-in account offers. Runs
    use print mode with built-in tools switched off and only Dendri's MCP tools
    allowed, so the CLI can do nothing on the computer except through Dendri.

    The request goes in on stdin as a stream-json message. That lets the next
    run's CLI start ahead of time and wait, already loaded and connected to
    Dendri's tools, so a request starts at once instead of waiting for it.
*/

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::bridge::SERVER_NAME;
use crate::cli::{self, Flow, Session, LIST_TIMEOUT};
use crate::executor::Executor;
use crate::prompt::{system_prompt, with_notes};
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::AgentSettings;
use crate::usage::{self, UsageReading, UsageSource};
use crate::AgentError;

const ID: &str = "claude-cli";
const PROGRAM: &str = "claude";
const INSTALL_HINT: &str =
    "Install Claude Code and sign in with `claude`, or set its path in Settings > Models.";
/// The official install page, opened by the app's Install button.
const INSTALL_PAGE: &str = "https://code.claude.com/docs/en/setup";
/// Claude Code signs in the first time it runs.
const SIGN_IN_ARGS: &[&str] = &[];
/** A CLI started ahead of time is replaced after this long unused, so a
change to the CLI or its sign-in since then is picked up. */
const WARM_FOR: Duration = Duration::from_secs(20 * 60);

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
    /// The CLI started ahead of time for the next request, if any.
    warm: tokio::sync::Mutex<Option<Warm>>,
}

/// A CLI that has started and waits on stdin for a request.
struct Warm {
    child: tokio::process::Child,
    model: String,
    started: Instant,
}

impl Warm {
    /// Whether it can take a request for `model` now.
    fn ready_for(&mut self, model: &str) -> bool {
        self.model == model
            && self.started.elapsed() < WARM_FOR
            && matches!(self.child.try_wait(), Ok(None))
    }
}

impl ClaudeCli {
    fn new(context: &ProviderContext) -> Self {
        Self {
            settings: context.settings.clone(),
            runtime: context.paths.runtime_dir(),
            bridge: context.bridge_program.clone(),
            executor: context.executor.clone(),
            warm: tokio::sync::Mutex::new(None),
        }
    }

    fn program(&self) -> Result<PathBuf, AgentError> {
        cli::resolve(&self.settings, ID, PROGRAM)
    }

    /** Writes the files a CLI reads when it starts. Notes kept about the user
    go with each request instead, so a CLI started early still gets the notes
    that fit the request. */
    fn write_run_files(&self) -> Result<(PathBuf, PathBuf), AgentError> {
        std::fs::create_dir_all(&self.runtime)?;
        let mcp = self.runtime.join("claude-mcp.json");
        let config =
            json!({ "mcpServers": { SERVER_NAME: { "command": self.bridge, "args": [] } } });
        std::fs::write(&mcp, serde_json::to_vec_pretty(&config)?)?;
        let prompt = self.runtime.join("system-prompt.md");
        std::fs::write(
            &prompt,
            system_prompt(&self.settings.custom_instructions, ""),
        )?;
        Ok((mcp, prompt))
    }

    /// Starts a CLI for `model` that waits on stdin for one request.
    fn start(&self, model: &str) -> Result<Warm, AgentError> {
        let program = self.program()?;
        let (mcp, prompt_file) = self.write_run_files()?;
        let owned = run_args(
            model,
            self.settings.thinking.effort(),
            &mcp.display().to_string(),
            &prompt_file.display().to_string(),
        );
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let child = cli::spawn(cli::command(&program, &args, &self.runtime), &program)?;
        Ok(Warm {
            child,
            model: model.to_owned(),
            started: Instant::now(),
        })
    }

    /// The CLI started ahead of time for `model` when it is still good, else a new one.
    async fn take_ready(&self, model: &str) -> Result<tokio::process::Child, AgentError> {
        let taken = self.warm.lock().await.take();
        if let Some(mut warm) = taken {
            if warm.ready_for(model) {
                tracing::info!(
                    waited_ms = warm.started.elapsed().as_millis(),
                    "using the Claude CLI started ahead of time"
                );
                return Ok(warm.child);
            }
            // A stale one is dropped here, which ends its process.
        }
        Ok(self.start(model)?.child)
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
            usage: UsageSource::Asked,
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

    async fn usage(&self) -> Result<UsageReading, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        tokio::time::timeout(LIST_TIMEOUT, read_usage(&program, &self.runtime))
            .await
            .map_err(|_| AgentError::UsageCheck {
                source_name: PROGRAM.into(),
                detail: "timed out".into(),
            })?
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        let child = self.take_ready(&request.model).await?;
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut reply = String::new();
        let mut failure = None;
        let mut words_streamed = false;
        let message = user_message(&with_notes(&request.memory, &request.prompt));
        // The CLI keeps reading stdin for more turns, so it closes once the result is in.
        let session = Session {
            input: &message,
            keep_input_open: true,
        };
        let streamed = cli::stream_child(child, &program, session, &request.cancel, |line| {
            handle_line(
                line,
                &request,
                &mut reply,
                &mut failure,
                &mut words_streamed,
            )
        })
        .await;
        forward.abort();
        // The next request finds a CLI already started.
        self.warm_up(&request.model).await;
        cli::settle(&program, &request.events, streamed, failure, reply)
    }

    async fn warm_up(&self, model: &str) {
        if model.is_empty() {
            return;
        }
        let mut slot = self.warm.lock().await;
        if slot.as_mut().is_some_and(|warm| warm.ready_for(model)) {
            return;
        }
        match self.start(model) {
            Ok(warm) => *slot = Some(warm),
            Err(error) => tracing::warn!(%error, "could not start the Claude CLI ahead of time"),
        }
    }
}

/** The arguments for one headless run. Dendri's own server is the only one, its
tools are allowed without the CLI's prompt (Dendri's gate still asks when its
settings say so), and the CLI's built-in tools are switched off. The reply
streams in word by word, so Dendri shows and speaks it as it is written.
`effort` sets how long the model thinks; none leaves the CLI's own setting. */
fn run_args(model: &str, effort: Option<&str>, mcp_config: &str, prompt_file: &str) -> Vec<String> {
    let allowed = format!("mcp__{SERVER_NAME}");
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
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
    .collect();
    if let Some(effort) = effort {
        args.extend(["--effort".to_owned(), effort.to_owned()]);
    }
    args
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
) -> Flow {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return Flow::Continue;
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
        Some("rate_limit_event") => {
            if let Some(usage) = event
                .get("rate_limit_info")
                .and_then(usage::from_claude_event)
            {
                let _ = request.events.send(RunEvent::Usage(usage));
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
            // One request per CLI: with the result in, it can exit.
            return Flow::EndInput;
        }
        _ => {}
    }
    Flow::Continue
}

/// One request as a stream-json line for the CLI's stdin.
fn user_message(text: &str) -> String {
    let message = json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
    });
    format!("{message}\n")
}

async fn list_models(program: &Path, working_dir: &Path) -> Result<Vec<ModelInfo>, AgentError> {
    let event = ask(
        program,
        working_dir,
        "dendri-models",
        json!({ "subtype": "initialize" }),
    )
    .await?
    .ok_or_else(|| AgentError::ModelList {
        source_name: PROGRAM.into(),
        detail: "the CLI exited without listing models; run `claude` once to sign in".into(),
    })?;
    parse_models(&event)
}

/** Asks for the usage limits `/usage` shows, with `get_usage`, skipping the
scan of past sessions that only `/usage`'s breakdown needs. */
async fn read_usage(program: &Path, working_dir: &Path) -> Result<UsageReading, AgentError> {
    let failed = |detail: String| AgentError::UsageCheck {
        source_name: PROGRAM.into(),
        detail,
    };
    let request = json!({ "subtype": "get_usage", "skip_behaviors": true });
    let event = ask(program, working_dir, "dendri-usage", request)
        .await?
        .ok_or_else(|| {
            failed("the CLI exited without answering; run `claude` once to sign in".into())
        })?;
    let response = event.get("response").unwrap_or(&Value::Null);
    usage::from_claude_usage(response).map_err(failed)
}

/** Sends one control request to a CLI started for nothing else, and returns
its `control_response`, or nothing when the CLI ends without one. */
async fn ask(
    program: &Path,
    working_dir: &Path,
    request_id: &str,
    request: Value,
) -> Result<Option<Value>, AgentError> {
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
    let line = json!({ "type": "control_request", "request_id": request_id, "request": request });
    stdin.write_all(format!("{line}\n").as_bytes()).await?;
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
        let answers = event.get("type").and_then(Value::as_str) == Some("control_response")
            && event
                .pointer("/response/request_id")
                .and_then(Value::as_str)
                == Some(request_id);
        if answers {
            drop(stdin);
            let _ = child.kill().await;
            return Ok(Some(event));
        }
    }
    Ok(None)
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
        let args = run_args("claude-x", Some("low"), "mcp.json", "prompt.md");
        let after = |flag: &str| {
            let at = args.iter().position(|arg| arg == flag).unwrap();
            args[at + 1].clone()
        };
        assert_eq!(after("--allowedTools"), "mcp__dendri");
        assert_eq!(after("--tools"), "");
        assert_eq!(after("--mcp-config"), "mcp.json");
        assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert!(!args.iter().any(|arg| arg.contains("dangerously")));
        assert_eq!(after("--effort"), "low");
        let own = run_args("claude-x", None, "mcp.json", "prompt.md");
        assert!(!own.iter().any(|arg| arg == "--effort"));
    }

    #[test]
    fn missing_model_list_is_an_error() {
        assert!(parse_models(&json!({ "type": "control_response" })).is_err());
    }
}
