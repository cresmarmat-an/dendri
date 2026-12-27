use dendri_desktop::DesktopError;

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("{0}")]
    Desktop(#[from] DesktopError),
    #[error("{0}")]
    System(#[from] dendri_desktop::system::SystemError),
    #[error("{name} is not installed or not on PATH")]
    CliMissing { name: String },
    #[error("{program} failed: {detail}")]
    Cli { program: String, detail: String },
    #[error("could not read the model list from {source_name}: {detail}")]
    ModelList { source_name: String, detail: String },
    #[error("could not read usage limits from {source_name}: {detail}")]
    UsageCheck { source_name: String, detail: String },
    #[error("no API key saved for {profile}")]
    MissingKey { profile: String },
    #[error("key storage failed: {0}")]
    Keyring(String),
    #[error("request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("{service} answered {status}: {body}")]
    Api {
        service: String,
        status: u16,
        body: String,
    },
    #[error("unexpected response: {0}")]
    Protocol(String),
    #[error("no tool named {0}")]
    UnknownTool(String),
    #[error("invalid arguments for {tool}: {detail}")]
    BadArguments { tool: String, detail: String },
    #[error("you declined {0}")]
    Declined(String),
    #[error(
        "not done: the user kept talking and added \"{0}\"; decide again with their whole request"
    )]
    HeardMore(String),
    #[error("{0}")]
    Private(String),
    #[error("the user blocked `{0}` in Settings, so Dendri does not do it. Tell the user, and do not work around it with other tools")]
    Blocked(String),
    #[error("stopped because you moved the mouse")]
    UserTookOver,
    #[error(
        "{app} needs real mouse input here, and borrowing the user's pointer is off in Settings"
    )]
    NeedsRealPointer { app: String },
    #[error("this system cannot show drawings over other apps, so tell the user in words instead")]
    NothingShown,
    #[error("take a screenshot first, so the drawing lands where you mean it")]
    NoScreenshot,
    #[error("stopped")]
    Cancelled,
    #[error("{0}")]
    File(String),
    #[error("{0}")]
    Plan(String),
    #[error("{0} cannot answer a question without its tools")]
    CannotAnswer(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
}
