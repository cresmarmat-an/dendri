/*!
    OpenAI Codex CLI (`codex`). Models come from `codex debug models`, keeping
    the ones the CLI marks for listing. Runs use `codex exec --json` in a
    read-only sandbox with Dendri's bridge added as an MCP server. Usage
    limits come from `codex app-server`, which answers
    `account/rateLimits/read` with the numbers Codex's own `/status` shows.

    A headless run cannot ask, so the CLI turns down any MCP tool it would ask
    about, and with a read-only sandbox it would ask about all of Dendri's. Dendri
    therefore marks its own server's tools as approved. That covers Dendri's tools
    only, and Dendri's own gate still asks before each action in ask mode and
    before terminal commands. The CLI's shell stays read-only.

    Config values are passed with `-c key=value`. Codex reads each value as TOML
    and falls back to a plain string, so paths and words need no quotes, which
    matters because quotes do not survive the Windows `.cmd` shim npm installs.
*/

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use dendri_core::i18n::t;
use serde_json::{json, Value};

use crate::bridge::{BridgeCommand, SERVER_NAME};
use crate::cli;
use crate::executor::Executor;
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest, SignIn,
};
use crate::settings::AgentSettings;
use crate::usage::{self, UsageReading, UsageSource};
use crate::AgentError;

const ID: &str = "codex-cli";
const PROGRAM: &str = "codex";
const INSTALL_HINT: &str = "Install the Codex CLI (`npm install -g @openai/codex`) and sign in with `codex`, or set its path in Settings > Models.";
/// The official install page, opened by the app's Install button.
const INSTALL_PAGE: &str = "https://github.com/openai/codex";
/// `codex login` opens the sign-in page.
const SIGN_IN_ARGS: &[&str] = &["login"];
/// Codex's own visibility value for models meant to be offered to users.
const LISTED: &str = "list";
/// The app server's request id for reading the limits.
const LIMITS_REQUEST: u64 = 2;
/// Part of the app server's error when no account is signed in.
const SIGNED_OUT: &str = "authentication required";
/// Shown when Codex has no signed-in account to read limits for.
const SIGN_IN_FOR_LIMITS: &str = "Sign in to Codex to see its limits.";

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| vec![Arc::new(CodexCli::new(context)) as Arc<dyn Provider>],
    }
}

struct CodexCli {
    settings: AgentSettings,
    runtime: PathBuf,
    bridge: BridgeCommand,
    executor: Executor,
}

impl CodexCli {
    fn new(context: &ProviderContext) -> Self {
        Self {
            settings: context.settings.clone(),
            runtime: context.paths.runtime_dir(),
            bridge: context.bridge.clone(),
            executor: context.executor.clone(),
        }
    }

    fn program(&self) -> Result<PathBuf, AgentError> {
        cli::resolve(&self.settings, ID, PROGRAM)
    }
}

#[async_trait]
impl Provider for CodexCli {
    fn id(&self) -> String {
        ID.to_owned()
    }

    fn name(&self) -> String {
        "OpenAI (Codex CLI)".to_owned()
    }

    async fn status(&self) -> ProviderStatus {
        match self.program() {
            Ok(path) => ProviderStatus::Ready {
                detail: path.display().to_string(),
            },
            Err(_) => ProviderStatus::Missing {
                detail: t(INSTALL_HINT).to_owned(),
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
            cli::command(&program, &["debug", "models"], &self.runtime),
            &program,
            None,
        )
        .await?;
        parse_models(&output)
    }

    async fn usage(&self) -> Result<UsageReading, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        read_usage(&program, &self.runtime).await
    }

    async fn answer(&self, model: &str, question: &str) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let args = answer_args(model);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let request = crate::provider::quiet_request(model, question, cli::ANSWER_TIMEOUT);
        let mut reply = String::new();
        let mut failure = None;
        let streamed = cli::stream_lines(
            cli::command(&program, &args, &self.runtime),
            &program,
            question,
            &request.cancel,
            |line| handle_line(line, &request, &mut reply, &mut failure),
        )
        .await;
        cli::settle(&program, &request.events, streamed, failure, reply)
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let program = self.program()?;
        std::fs::create_dir_all(&self.runtime)?;
        let owned = run_args(
            &request.model,
            self.settings.thinking.effort(),
            &self.bridge,
        );
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let prompt = format!(
            "{}\n\nRequest:\n{}",
            system_prompt(&self.settings.custom_instructions, &request.memory),
            request.prompt
        );
        self.executor.begin_run(request.cancel.clone());
        let forward = crate::provider::forward_tool_events(&self.executor, &request);
        let mut reply = String::new();
        let mut failure = None;
        let streamed = cli::stream_lines(
            cli::command(&program, &args, &self.runtime),
            &program,
            &prompt,
            &request.cancel,
            |line| handle_line(line, &request, &mut reply, &mut failure),
        )
        .await;
        forward.abort();
        cli::settle(&program, &request.events, streamed, failure, reply)
    }
}

/** Starts `codex app-server` and asks it for the account's limits. Its input
stays open until the answer comes, because the server stops reading at the
end of input before it has answered. */
async fn read_usage(program: &Path, working_dir: &Path) -> Result<UsageReading, AgentError> {
    let mut probe = cli::Probe::start(program, &["app-server"], working_dir)?;
    let requests = [
        json!({ "id": 1, "method": "initialize", "params": { "clientInfo": {
            "name": "dendri", "version": env!("CARGO_PKG_VERSION") } } }),
        json!({ "method": "initialized" }),
        json!({ "id": LIMITS_REQUEST, "method": "account/rateLimits/read",
            "params": { "excludeResetCreditDetails": true } }),
    ];
    for request in requests {
        probe.send(&request.to_string()).await?;
    }
    let message = probe
        .answer(cli::LIST_TIMEOUT, |line| {
            serde_json::from_str::<Value>(line)
                .ok()
                .filter(|message| message.get("id").and_then(Value::as_u64) == Some(LIMITS_REQUEST))
        })
        .await
        .map_err(usage_failure)?;
    limits_answer(&message).map_err(usage_failure)
}

/// The app server's answer: the limits, a note to sign in, or its error.
fn limits_answer(message: &Value) -> Result<UsageReading, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("it refused the request");
        if text.to_lowercase().contains(SIGNED_OUT) {
            return Ok(UsageReading::NoLimits(t(SIGN_IN_FOR_LIMITS).to_owned()));
        }
        return Err(text.to_owned());
    }
    message
        .get("result")
        .map(usage::from_codex_rate_limits)
        .ok_or_else(|| "its answer had no limits in it".to_owned())
}

fn usage_failure(detail: String) -> AgentError {
    AgentError::UsageCheck {
        source_name: PROGRAM.into(),
        detail,
    }
}

/** The arguments for one headless run of `model` with Dendri's bridge at
`bridge`. `effort` sets how long the model reasons; none leaves the CLI's own
setting. The prompt comes last, on stdin. */
/** The arguments for one plain question: no MCP servers at all, not Dendri's
and not the user's, a read-only sandbox, nothing kept as a session, and quick
thinking. The question comes in on stdin. */
fn answer_args(model: &str) -> Vec<String> {
    [
        "exec",
        "--json",
        "--skip-git-repo-check",
        "--ephemeral",
        "-s",
        "read-only",
        "-m",
        model,
        "-c",
        "approval_policy=never",
        "-c",
        "model_reasoning_effort=low",
        "-c",
        "mcp_servers={}",
        "-",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

fn run_args(model: &str, effort: Option<&str>, bridge: &BridgeCommand) -> Vec<String> {
    let [command, bridge_file] = bridge.codex_overrides(SERVER_NAME);
    let mut args: Vec<String> = [
        "exec",
        "--json",
        "--skip-git-repo-check",
        "-s",
        "read-only",
        "-m",
        model,
        "-c",
        "approval_policy=never",
        "-c",
        &command,
        "-c",
        &bridge_file,
        "-c",
        &format!("mcp_servers.{SERVER_NAME}.default_tools_approval_mode=approve"),
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    if let Some(effort) = effort {
        args.extend(["-c".to_owned(), format!("model_reasoning_effort={effort}")]);
    }
    args.push("-".to_owned());
    args
}

fn handle_line(line: &str, request: &RunRequest, reply: &mut String, failure: &mut Option<String>) {
    let Ok(event) = serde_json::from_str::<Value>(line) else {
        return;
    };
    match event.get("type").and_then(Value::as_str) {
        Some("item.completed")
            if event.pointer("/item/type").and_then(Value::as_str) == Some("agent_message") =>
        {
            if let Some(text) = event.pointer("/item/text").and_then(Value::as_str) {
                let _ = request.events.send(RunEvent::Text(text.to_owned()));
                *reply = text.to_owned();
            }
        }
        Some("error") | Some("turn.failed") => {
            let detail = event
                .get("message")
                .or_else(|| event.pointer("/error/message"))
                .and_then(Value::as_str)
                .unwrap_or("the run failed");
            *failure = Some(detail.to_owned());
        }
        _ => {}
    }
}

fn parse_models(output: &str) -> Result<Vec<ModelInfo>, AgentError> {
    let fail = |detail: String| AgentError::ModelList {
        source_name: PROGRAM.into(),
        detail,
    };
    let parsed: Value =
        serde_json::from_str(output.trim()).map_err(|error| fail(error.to_string()))?;
    let list = parsed
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| fail("no `models` list".into()))?;
    Ok(list
        .iter()
        .filter(|model| {
            model
                .get("visibility")
                .and_then(Value::as_str)
                .is_none_or(|visibility| visibility == LISTED)
        })
        .filter_map(|model| {
            let id = model.get("slug").and_then(Value::as_str)?.to_owned();
            let label = model
                .get("display_name")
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

    #[test]
    fn hidden_models_are_left_out() {
        let output = r#"{"models":[
            {"slug":"one","display_name":"One","visibility":"list"},
            {"slug":"two","visibility":"hide"},
            {"slug":"three"}
        ]}"#;
        let ids: Vec<String> = parse_models(output)
            .unwrap()
            .into_iter()
            .map(|model| model.id)
            .collect();
        assert_eq!(ids, ["one", "three"]);
    }

    #[test]
    fn dendri_tools_are_approved_and_nothing_else_is_opened_up() {
        let bridge = BridgeCommand::new(
            "C:/Dendri/dendri-bridge.exe".into(),
            std::path::Path::new("C:/Data/bridge.json"),
        );
        let args = run_args("gpt-x", Some("low"), &bridge);
        let configs: Vec<&str> = args
            .windows(2)
            .filter(|pair| pair[0] == "-c")
            .map(|pair| pair[1].as_str())
            .collect();
        assert!(configs.contains(&"approval_policy=never"));
        assert!(configs.contains(&"mcp_servers.dendri.command=C:/Dendri/dendri-bridge.exe"));
        assert!(configs.contains(&"mcp_servers.dendri.env.DENDRI_BRIDGE_FILE=C:/Data/bridge.json"));
        assert!(configs.contains(&"mcp_servers.dendri.default_tools_approval_mode=approve"));
        assert!(configs.contains(&"model_reasoning_effort=low"));
        let sandbox = args.iter().position(|arg| arg == "-s").unwrap();
        assert_eq!(
            args[sandbox + 1],
            "read-only",
            "the CLI's own shell stays read-only"
        );
        assert!(!args
            .iter()
            .any(|arg| arg.contains("danger") || arg.contains("bypass")));
        assert_eq!(args.last().map(String::as_str), Some("-"));
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(parse_models("not json").is_err());
    }

    #[test]
    fn a_signed_out_account_is_asked_to_sign_in() {
        let signed_out = json!({ "id": 2, "error": { "code": -32600,
            "message": "codex account authentication required to read rate limits" } });
        assert_eq!(
            limits_answer(&signed_out),
            Ok(UsageReading::NoLimits(SIGN_IN_FOR_LIMITS.to_owned()))
        );
        let other = json!({ "id": 2, "error": { "message": "backend unavailable" } });
        assert_eq!(limits_answer(&other), Err("backend unavailable".to_owned()));
        let limits = json!({ "id": 2, "result": { "rateLimits": {
            "primary": { "usedPercent": 40, "windowDurationMins": 300 } } } });
        assert_eq!(
            limits_answer(&limits).unwrap().limits()[0].limit,
            "5-hour limit"
        );
    }
}
