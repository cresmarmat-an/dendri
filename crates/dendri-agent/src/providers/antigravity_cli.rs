/*!
    Google Antigravity CLI (`agy`). Models come from `agy models` and usage
    limits from `agy usage --json`, the same numbers its `/usage` panel shows.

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
    when stdout is a pipe. That also lets the next request's CLI start ahead
    of time and wait, so a request does not wait seconds for it to start.
*/

use dendri_core::{i18n::t, tr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::bridge::BridgeCommand;
use crate::cli::{self, WarmSlot};
use crate::executor::Executor;
use crate::mcp_config::{self, Installed};
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::AgentSettings;
use crate::usage::{self, UsageReading, UsageSource};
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
/** A CLI started ahead of time is replaced after this long unused, so a
change to the CLI or its sign-in since then is picked up. */
const WARM_FOR: Duration = Duration::from_secs(20 * 60);
/** Told to the model with every request. A run in the background cannot ask
before the CLI's own tools, so the CLI refuses them and ends the run with no
answer; Dendri's tools ask through Dendri instead. */
const OWN_TOOLS_REFUSED: &str = "In this session only the `dendri` tools work. The program's own tools for running commands, reading or writing files and fetching web pages are refused and end the session with no answer, so never call them. For a terminal command use dendri's `run_command`, which asks the user when needed; to see what is open, take a screenshot.";
/// How long the model thinks before a plain answer.
const ANSWER_EFFORT: &str = "low";
/// Put before a plain question, which needs no tools of any kind.
const ANSWER_ONLY: &str =
    "Answer with text only. Do not call any tool, the program's own or Dendri's.";
/// Part of what the CLI writes when it refuses one of its own tools in a background run.
const HEADLESS_REFUSAL: &str = "headless mode cannot prompt";
/// What comes right before the refused tool's kind in that message.
const REFUSED_KIND_BEFORE: &str = "required the \"";
/// Words in the CLI's answer when it is older than `agy usage` (version 1.5.22).
const TOO_OLD: &[&str] = &[
    "unknown command",
    "unknown flag",
    "no such command",
    "unrecognized",
];
/// Words in the CLI's answer when it uses a Gemini API key, which has no plan limits.
const API_KEY: &[&str] = &["api key"];
/// Words in the CLI's answer when no account is signed in.
const SIGNED_OUT: &[&str] = &[
    "not signed in",
    "not logged in",
    "login required",
    "unauthenticated",
    "sign in",
];
const UPDATE_FOR_LIMITS: &str =
    "Update the Antigravity CLI to version 1.5.22 or later to see its limits.";
const NO_LIMITS_WITH_KEY: &str =
    "No plan limits to show with a Gemini API key. Google AI Studio shows that key's use.";
const SIGN_IN_FOR_LIMITS: &str = "Sign in to the Antigravity CLI with `agy` to see its limits.";

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| vec![Arc::new(AntigravityCli::new(context)) as Arc<dyn Provider>],
    }
}

struct AntigravityCli {
    settings: AgentSettings,
    runtime: PathBuf,
    bridge: BridgeCommand,
    executor: Executor,
    /// The CLI started ahead of time for the next request, if any.
    warm: WarmSlot,
}

impl AntigravityCli {
    fn new(context: &ProviderContext) -> Self {
        Self {
            settings: context.settings.clone(),
            runtime: context.paths.runtime_dir(),
            bridge: context.bridge.clone(),
            executor: context.executor.clone(),
            warm: WarmSlot::new(WARM_FOR),
        }
    }

    fn program(&self) -> Result<PathBuf, AgentError> {
        cli::resolve(&self.settings, ID, PROGRAM)
    }

    /** Starts a CLI for `model` that waits on stdin for one request. The
    request carries Dendri's instructions itself, so a CLI started before the
    request is known serves it the same. */
    fn start(&self, model: &str) -> Result<tokio::process::Child, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let owned = run_args(model, self.settings.thinking.effort());
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        cli::spawn(cli::command(&program, &args, &self.runtime), &program)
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
                    detail: t(INSTALL_HINT).to_owned(),
                }
            }
        };
        match self.connect_tools() {
            Ok(_) => ProviderStatus::Ready {
                detail: tr!("{}, connected to Dendri's tools", program.display()),
            },
            Err(error) => ProviderStatus::NeedsSetup {
                detail: format!(
                    "Dendri could not add its tools to the CLI's MCP config ({error}). Add a server named \"{SERVER_NAME}\" with command \"{}\" and arguments {} to {}.",
                    self.bridge.program.display(),
                    serde_json::Value::from(self.bridge.args()),
                    GLOBAL_CONFIG.join("/") + " in your home folder",
                ),
            },
        }
    }

    fn help(&self) -> ProviderHelp {
        ProviderHelp {
            is_program: true,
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

    async fn usage(&self) -> Result<UsageReading, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let mut child = cli::command(&program, &["usage", "--json"], &self.runtime)
            .spawn()
            .map_err(|error| cli::failure(&program, error.to_string()))?;
        drop(child.stdin.take());
        let output = tokio::time::timeout(cli::LIST_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| usage_failure("timed out".into()))??;
        usage_answer(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        )
        .map_err(usage_failure)
    }

    async fn answer(&self, model: &str, question: &str) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let owned = run_args(model, Some(ANSWER_EFFORT));
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let child = cli::spawn(cli::command(&program, &args, &self.runtime), &program)?;
        let prompt = format!("{ANSWER_ONLY}\n\n{question}");
        let mut input = json!({ "event": "user", "message": { "content": prompt } }).to_string();
        input.push('\n');
        // No run begins on the executor, so any reach for Dendri's tools is refused.
        let request = crate::provider::quiet_request(model, question, cli::ANSWER_TIMEOUT);
        let mut stream = Stream::default();
        let session = cli::Session {
            input: &input,
            keep_input_open: true,
        };
        let streamed = cli::stream_child(child, &program, session, &request.cancel, |line| {
            stream.line(line, &request)
        })
        .await;
        let Stream { reply, failure, .. } = stream;
        cli::settle(&program, &request.events, streamed, failure, reply)
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        if let Err(error) = self.connect_tools() {
            let note = format!("Dendri could not add its tools to the Antigravity CLI: {error}");
            let _ = request.events.send(RunEvent::Note(note));
        }
        let child = self
            .warm
            .take(&request.model, || self.start(&request.model))
            .await?;
        let prompt = format!(
            "{}\n{OWN_TOOLS_REFUSED}\n\nRequest:\n{}",
            system_prompt(&self.settings.custom_instructions, &request.memory),
            request.prompt
        );
        let mut input = json!({ "event": "user", "message": { "content": prompt } }).to_string();
        input.push('\n');
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut stream = Stream::default();
        let session = cli::Session {
            input: &input,
            keep_input_open: true,
        };
        let streamed = cli::stream_child(child, &program, session, &request.cancel, |line| {
            stream.line(line, &request)
        })
        .await;
        forward.abort();
        // The next request finds a CLI already started.
        self.warm_up(&request.model).await;
        let Stream { reply, failure, .. } = stream;
        let (streamed, failure) = match streamed {
            Ok(stderr) => match refused_tool(&stderr) {
                Some(kind) => (Ok(String::new()), failure.or(Some(refused_message(&kind)))),
                None => (Ok(stderr), failure),
            },
            Err(error) => (Err(error), failure),
        };
        cli::settle(&program, &request.events, streamed, failure, reply)
    }

    async fn warm_up(&self, model: &str) {
        if model.is_empty() {
            return;
        }
        self.warm.fill(model, || self.start(model)).await;
    }
}

/** The arguments for one run of `model`: one stream-json request in on
stdin, stream-json events out. `effort` sets how long the model thinks; none
leaves the CLI's own setting. */
fn run_args(model: &str, effort: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--model",
        model,
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    if let Some(effort) = effort {
        args.extend(["--effort".to_owned(), effort.to_owned()]);
    }
    args
}

/** Which of its own tools the CLI refused, from what it writes when a headless
run reaches for one: `a tool required the "read_file" permission that
headless mode cannot prompt for`. */
fn refused_tool(stderr: &str) -> Option<String> {
    if !stderr.contains(HEADLESS_REFUSAL) {
        return None;
    }
    let after = stderr.split(REFUSED_KIND_BEFORE).nth(1)?;
    let kind = after.split('"').next()?.trim();
    (!kind.is_empty()).then(|| kind.to_owned())
}

/// What went wrong when the CLI refused one of its own tools, in plain words.
fn refused_message(kind: &str) -> String {
    format!(
        "The Antigravity CLI stopped because its model reached for its own \"{kind}\" tool, which a run in the background cannot ask you about. Ask again: Dendri tells it to use only Dendri's tools."
    )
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
/** What `agy usage --json` printed: its report, or why there is none. The
CLI's wording for these cases is not documented, so each is told apart by
the words it would have to contain. */
fn usage_answer(stdout: &str, stderr: &str) -> Result<UsageReading, String> {
    let problem = match usage::from_antigravity_report(stdout) {
        Ok(reading) => return Ok(reading),
        Err(problem) => problem,
    };
    let said = format!("{stderr}\n{stdout}").to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if says(TOO_OLD) {
        return Ok(UsageReading::NoLimits(t(UPDATE_FOR_LIMITS).to_owned()));
    }
    if says(API_KEY) {
        return Ok(UsageReading::NoLimits(t(NO_LIMITS_WITH_KEY).to_owned()));
    }
    if says(SIGNED_OUT) {
        return Ok(UsageReading::NoLimits(t(SIGN_IN_FOR_LIMITS).to_owned()));
    }
    let written = stderr.trim();
    Err(if written.is_empty() {
        problem
    } else {
        written.lines().last().unwrap_or(written).to_owned()
    })
}

fn usage_failure(detail: String) -> AgentError {
    AgentError::UsageCheck {
        source_name: PROGRAM.into(),
        detail,
    }
}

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

    #[test]
    fn usage_failures_say_what_to_do() {
        assert_eq!(
            usage_answer("", "Error: unknown command \"usage\" for \"agy\""),
            Ok(UsageReading::NoLimits(UPDATE_FOR_LIMITS.to_owned()))
        );
        assert_eq!(
            usage_answer("", "You are not signed in. Run agy login."),
            Ok(UsageReading::NoLimits(SIGN_IN_FOR_LIMITS.to_owned()))
        );
        assert_eq!(
            usage_answer("", "usage is unavailable with a Gemini API key"),
            Ok(UsageReading::NoLimits(NO_LIMITS_WITH_KEY.to_owned()))
        );
        assert_eq!(
            usage_answer("", "boom\nnetwork down"),
            Err("network down".to_owned())
        );
        let report = r#"{"groups":[{"name":"Gemini Models","buckets":[{"window":"5h","remaining_fraction":0.5}]}]}"#;
        assert_eq!(usage_answer(report, "").unwrap().limits().len(), 1);
    }

    #[test]
    fn a_refused_own_tool_is_named_in_plain_words() {
        let stderr = "jetski: no output produced \u{2014} a tool required the \"read_file\" permission that headless mode cannot prompt for, so it was auto-denied.";
        assert_eq!(refused_tool(stderr).as_deref(), Some("read_file"));
        assert!(refused_message("read_file").contains("\"read_file\" tool"));
        assert!(refused_tool("some other warning").is_none());
        assert!(refused_tool("").is_none());
    }

    #[test]
    fn effort_goes_with_the_model_when_set() {
        let quick = run_args("gemini-x", Some("low"));
        let at = quick.iter().position(|arg| arg == "--effort").unwrap();
        assert_eq!(quick[at + 1], "low");
        assert!(!run_args("gemini-x", None)
            .iter()
            .any(|arg| arg == "--effort"));
    }
}
