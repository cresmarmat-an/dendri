use dendri_core::{i18n::t, tr};
use dendri_desktop::DesktopError;

use crate::refusal::Refusal;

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
    #[error("{}", unreachable_words(.0))]
    Http(#[from] reqwest::Error),
    #[error("{0}")]
    Refused(Refusal),
    #[error("{}", cut_short_words(service))]
    CutShort { service: String },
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

/// Why a request got no answer, naming the computer it was sent to.
fn unreachable_words(error: &reqwest::Error) -> String {
    let host = error
        .url()
        .and_then(reqwest::Url::host_str)
        .unwrap_or_else(|| t("the service"));
    if error.is_timeout() {
        tr!("{} took too long to answer. Try again in a moment.", host)
    } else if error.is_decode() {
        tr!("{} sent an answer Dendri could not read. Try again, or choose another model in Settings > Models.", host)
    } else {
        tr!("Could not reach {}. Check your internet connection, or the address in Settings > Providers, and try again.", host)
    }
}

fn cut_short_words(service: &str) -> String {
    tr!("The answer stops early because your {} credits ran out. Add credits there, or choose a cheaper model in Settings > Models.", service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendri_core::i18n;

    #[tokio::test]
    async fn a_service_that_does_not_answer_is_named_in_plain_words() {
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("a client");
        // Nothing listens on port 1.
        let error = http.get("http://127.0.0.1:1/v1").send().await;
        let error = AgentError::from(error.expect_err("nobody answers"));
        assert_eq!(
            error.to_string(),
            "Could not reach 127.0.0.1. Check your internet connection, or the address in Settings > Providers, and try again."
        );
        let cut = AgentError::CutShort {
            service: "OpenRouter".into(),
        };
        for language in i18n::languages().iter().skip(1) {
            let missing = i18n::missing_in(language.code, || {
                let _ = (error.to_string(), cut.to_string());
            });
            assert!(missing.is_empty(), "{}: {missing:#?}", language.code);
        }
    }
}
