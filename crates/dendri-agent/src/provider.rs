use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use dendri_core::AppPaths;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::api::ApiFormatEntry;
use crate::executor::Executor;
use crate::mark::{Mark, MarkStage};
use crate::settings::{AgentSettings, ControlMode};
use crate::usage::{UsageReading, UsageSource};
use crate::AgentError;

/// A model as its provider reported it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    pub description: String,
}

/// Whether a provider can be used right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderStatus {
    Ready {
        detail: String,
    },
    /// Usable, but something needs the user's attention first.
    NeedsSetup {
        detail: String,
    },
    Missing {
        detail: String,
    },
}

/// How a user gets a provider working, offered in the app as one click each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderHelp {
    /// The official page for installing it, when it is missing.
    pub install_page: Option<String>,
    /// The command that signs in, run in a console window of its own.
    pub sign_in: Option<SignIn>,
    /// Where its usage limits come from, if it reports them at all.
    pub usage: UsageSource,
    /** It is a program Dendri finds on `PATH`, so Settings lets the user give
    its full path instead. */
    pub is_program: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// A small copy of what Dendri last saw, for the live view.
#[derive(Clone, PartialEq)]
pub struct Glimpse {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA pixels, `width * height * 4` bytes.
    pub rgba: std::sync::Arc<[u8]>,
}

impl std::fmt::Debug for Glimpse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Glimpse")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Progress of a run, sent to the UI as it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// Text from the model, appended to the reply.
    Text(String),
    /** A tool call started. `tool` names it, `summary` says what it does and
    `intent` is the model's own words for why, when it gave them. */
    ToolStarted {
        tool: String,
        summary: String,
        intent: Option<String>,
    },
    /// Dendri looked at the screen; a small copy for the live view.
    Looked(Glimpse),
    /** Where a call lands on screen, for the pointer layer. `call` numbers the
    call, so the layer can say when Dendri's pointer has reached it. */
    Mark {
        mark: Mark,
        stage: MarkStage,
        call: u64,
    },
    /// The last tool call finished; `false` when it failed or was declined.
    ToolFinished { ok: bool, detail: String },
    /// A note about the run itself, such as which model answered.
    Note(String),
    /// How much of a usage limit the provider says has been used.
    Usage(crate::usage::Usage),
    /** Something the program reported on the side, such as a refused tool. The UI
    shows it when the run ends without a reply, because then it is the reason. */
    Warning(String),
}

pub struct RunRequest {
    pub prompt: String,
    /// Notes Dendri remembers that bear on this request, one per line; empty for none.
    pub memory: String,
    pub model: String,
    pub mode: ControlMode,
    pub events: mpsc::UnboundedSender<RunEvent>,
    pub cancel: CancellationToken,
}

/**
    A request for a plain answer, so a provider can read the reply with its
    usual parser. Its events go nowhere and it never begins a run on the
    executor, so Dendri's tools stay refused for the whole time. It stops
    itself after `limit`.
*/
pub fn quiet_request(model: &str, question: &str, limit: std::time::Duration) -> RunRequest {
    let (events, _ignored) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(limit).await;
        stop.cancel();
    });
    RunRequest {
        prompt: question.to_owned(),
        memory: String::new(),
        model: model.to_owned(),
        mode: ControlMode::Ask,
        events,
        cancel,
    }
}

/// A source of models: a CLI or an API endpoint with your key.
#[async_trait]
pub trait Provider: Send + Sync {
    /// Stable id saved in settings, such as `claude-cli`.
    fn id(&self) -> String;
    /// Name shown in the picker.
    fn name(&self) -> String;
    async fn status(&self) -> ProviderStatus;
    /// Where to install it and how to sign in, for the app's setup buttons.
    fn help(&self) -> ProviderHelp {
        ProviderHelp::default()
    }
    /// Models as reported live by the CLI or API. Never a built-in list.
    async fn models(&self) -> Result<Vec<ModelInfo>, AgentError>;
    /// Runs one request to completion and returns the final reply.
    async fn run(&self, request: RunRequest) -> Result<String, AgentError>;
    /** Gets ready to answer with `model` soon, such as by starting its program
    ahead of time, so the next request does not wait for it. Calling it again
    while ready does nothing. */
    async fn warm_up(&self, _model: &str) {}
    /** Answers one plain question with `model` and no tools at all, Dendri's
    or the program's own, for Dendri's housekeeping such as summing up older
    conversation. It never touches the desktop. */
    async fn answer(&self, _model: &str, _question: &str) -> Result<String, AgentError> {
        Err(AgentError::CannotAnswer(self.name()))
    }
    /** Asks the provider's program for its usage limits now, exactly as it
    reports them. Only a provider whose `help().usage` is `UsageSource::Asked`
    can answer; the rest say so. */
    async fn usage(&self) -> Result<UsageReading, AgentError> {
        Err(AgentError::UsageCheck {
            source_name: self.name(),
            detail: "it cannot be asked for its limits".into(),
        })
    }
}

/// What providers are built from.
#[derive(Clone)]
pub struct ProviderContext {
    pub settings: AgentSettings,
    pub paths: AppPaths,
    /// How CLIs start `dendri-bridge` to reach Dendri's tools.
    pub bridge: crate::bridge::BridgeCommand,
    pub executor: Executor,
    pub formats: Arc<Vec<ApiFormatEntry>>,
    pub http: reqwest::Client,
}

/// One file under `providers/`. Most build one provider; BYOK builds one per saved profile.
pub struct ProviderFactory {
    pub build: fn(&ProviderContext) -> Vec<Arc<dyn Provider>>,
}

/// Every provider from every factory, in catalog order.
pub fn build_providers(context: &ProviderContext) -> Vec<Arc<dyn Provider>> {
    crate::provider_catalog::all()
        .iter()
        .flat_map(|factory| (factory.build)(context))
        .collect()
}

/**
    Copies the executor's tool events into a run's event stream until the
    returned task is aborted.
*/
pub fn forward_tool_events(
    executor: &Executor,
    request: &RunRequest,
) -> tokio::task::JoinHandle<()> {
    let mut events = executor.subscribe();
    let sender = request.events.clone();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if sender.send(event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}
