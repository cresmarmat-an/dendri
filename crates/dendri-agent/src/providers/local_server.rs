/*!
    Model servers running on the user's own computer, such as Ollama and LM
    Studio. They speak the OpenAI-compatible API, need no key or account, and
    list their own models; Dendri runs the tool loop itself, as with a key.
*/

use dendri_core::{i18n::t, tr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use super::byok::run_tool_loop;
use crate::api::{ApiFormatEntry, Endpoint, Turn};
use crate::executor::Executor;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunRequest,
};
use crate::settings::{AgentSettings, LocalServer};
use crate::AgentError;

/// Prefix of every local server's provider id; the server's id follows it.
pub const ID_PREFIX: &str = "local:";
/// The API dialect local servers speak.
const FORMAT: &str = "openai-chat";
/// Local servers ignore the key, but the API still expects one.
const PLACEHOLDER_KEY: &str = "local";
/// How long a server gets to say it is running before it counts as off.
const REACH_TIMEOUT: Duration = Duration::from_millis(1500);

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| {
            context
                .settings
                .local_servers
                .iter()
                .map(|server| Arc::new(Local::new(context, server)) as Arc<dyn Provider>)
                .collect()
        },
    }
}

struct Local {
    server: LocalServer,
    settings: AgentSettings,
    formats: Arc<Vec<ApiFormatEntry>>,
    http: reqwest::Client,
    executor: Executor,
}

impl Local {
    fn new(context: &ProviderContext, server: &LocalServer) -> Self {
        Self {
            server: server.clone(),
            settings: context.settings.clone(),
            formats: Arc::clone(&context.formats),
            http: context.http.clone(),
            executor: context.executor.clone(),
        }
    }

    fn format(&self) -> Result<&ApiFormatEntry, AgentError> {
        self.formats
            .iter()
            .find(|entry| entry.id == FORMAT)
            .ok_or_else(|| AgentError::Protocol(format!("unknown API format `{FORMAT}`")))
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint {
            service: self.server.name.clone(),
            base_url: self.server.base_url.trim().to_owned(),
            key: PLACEHOLDER_KEY.to_owned(),
            headers: Vec::new(),
        }
    }
}

/// What a server's model list says about it: `None` when it did not answer.
fn status_for(server: &LocalServer, models: Option<usize>) -> ProviderStatus {
    match models {
        None => ProviderStatus::Missing {
            detail: tr!(
                "Not running at {}. {}",
                server.base_url,
                t(&server.start_hint)
            ),
        },
        Some(0) => ProviderStatus::NeedsSetup {
            detail: tr!("Running, with no models yet. {}", t(&server.start_hint)),
        },
        Some(1) => ProviderStatus::Ready {
            detail: t("Running, 1 model").to_owned(),
        },
        Some(count) => ProviderStatus::Ready {
            detail: tr!("Running, {} models", count),
        },
    }
}

#[async_trait]
impl Provider for Local {
    fn id(&self) -> String {
        format!("{ID_PREFIX}{}", self.server.id)
    }

    fn name(&self) -> String {
        tr!("{} (on this computer)", self.server.name)
    }

    fn help(&self) -> ProviderHelp {
        ProviderHelp {
            install_page: Some(self.server.install_page.clone()),
            ..ProviderHelp::default()
        }
    }

    async fn status(&self) -> ProviderStatus {
        let format = match self.format() {
            Ok(format) => format,
            Err(error) => {
                return ProviderStatus::Missing {
                    detail: error.to_string(),
                }
            }
        };
        let listed = tokio::time::timeout(
            REACH_TIMEOUT,
            format.format.models(&self.http, &self.endpoint()),
        )
        .await;
        status_for(
            &self.server,
            listed.ok().and_then(Result::ok).map(|models| models.len()),
        )
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AgentError> {
        self.format()?
            .format
            .models(&self.http, &self.endpoint())
            .await
    }

    async fn answer(&self, model: &str, question: &str) -> Result<String, AgentError> {
        let format = &self.format()?.format;
        let endpoint = self.endpoint();
        let transcript = vec![Turn::User(question.to_owned())];
        let reply = tokio::time::timeout(
            crate::cli::ANSWER_TIMEOUT,
            format.complete(&self.http, &endpoint, model, "", &[], &transcript),
        )
        .await
        .map_err(|_| AgentError::Protocol("the server did not answer in time".to_owned()))??
        .whole(&endpoint)?;
        Ok(reply.text.trim().to_owned())
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let format = &self.format()?.format;
        run_tool_loop(
            format.as_ref(),
            &self.http,
            &self.endpoint(),
            &self.executor,
            &self.settings,
            request,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_told_apart_by_whether_it_answers_and_has_models() {
        let ollama = AgentSettings::default()
            .local_servers
            .into_iter()
            .find(|server| server.id == "ollama")
            .expect("Ollama is listed by default");
        assert!(matches!(
            status_for(&ollama, None),
            ProviderStatus::Missing { detail } if detail.contains("localhost:11434")
        ));
        assert!(matches!(
            status_for(&ollama, Some(0)),
            ProviderStatus::NeedsSetup { .. }
        ));
        assert_eq!(
            status_for(&ollama, Some(3)),
            ProviderStatus::Ready {
                detail: "Running, 3 models".into()
            }
        );
    }
}
