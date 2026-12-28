/*!
    Your own API keys. Each saved profile becomes a provider; its models come from
    the API's model list, and Dendri runs the tool loop itself with the profile's
    API format.
*/

use dendri_core::tr;
use std::sync::Arc;

use async_trait::async_trait;

use crate::api::{
    ApiFormat, ApiFormatEntry, Completion, Endpoint, ToolDefinition, ToolResult, Turn,
};
use crate::executor::Executor;
use crate::keys;
use crate::profiles::{endpoint_for, models_for};
use crate::prompt::system_prompt;
use crate::provider::{
    ModelInfo, Provider, ProviderContext, ProviderFactory, ProviderHelp, ProviderStatus, RunEvent,
    RunRequest,
};
use crate::settings::{AgentSettings, ByokProfile};
use crate::usage::UsageSource;
use crate::AgentError;

/// Prefix of every BYOK provider id; the profile id follows it.
pub const ID_PREFIX: &str = "byok:";

pub fn register() -> ProviderFactory {
    ProviderFactory {
        build: |context| {
            context
                .settings
                .byok
                .iter()
                .map(|profile| Arc::new(Byok::new(context, profile)) as Arc<dyn Provider>)
                .collect()
        },
    }
}

struct Byok {
    profile: ByokProfile,
    settings: AgentSettings,
    formats: Arc<Vec<ApiFormatEntry>>,
    http: reqwest::Client,
    executor: Executor,
}

impl Byok {
    fn new(context: &ProviderContext, profile: &ByokProfile) -> Self {
        Self {
            profile: profile.clone(),
            settings: context.settings.clone(),
            formats: Arc::clone(&context.formats),
            http: context.http.clone(),
            executor: context.executor.clone(),
        }
    }

    fn format(&self) -> Result<&ApiFormatEntry, AgentError> {
        self.formats
            .iter()
            .find(|entry| entry.id == self.profile.format)
            .ok_or_else(|| {
                AgentError::Protocol(format!("unknown API format `{}`", self.profile.format))
            })
    }

    fn endpoint(&self) -> Result<Endpoint, AgentError> {
        let key = keys::load(&self.profile.id)?.ok_or_else(|| AgentError::MissingKey {
            profile: self.profile.name.clone(),
        })?;
        Ok(endpoint_for(&self.profile, self.format()?, key))
    }
}

#[async_trait]
impl Provider for Byok {
    fn id(&self) -> String {
        format!("{ID_PREFIX}{}", self.profile.id)
    }

    fn name(&self) -> String {
        format!("{} (your key)", self.profile.name)
    }

    /// The APIs report their rate limits with every reply.
    fn help(&self) -> ProviderHelp {
        ProviderHelp {
            usage: UsageSource::Replies,
            ..ProviderHelp::default()
        }
    }

    async fn status(&self) -> ProviderStatus {
        match (self.format(), keys::load(&self.profile.id)) {
            (Err(error), _) => ProviderStatus::Missing {
                detail: error.to_string(),
            },
            (_, Err(error)) => ProviderStatus::Missing {
                detail: error.to_string(),
            },
            (Ok(format), Ok(None)) => ProviderStatus::NeedsSetup {
                detail: tr!("Add a key. {}", format.key_hint),
            },
            (Ok(format), Ok(Some(_))) => ProviderStatus::Ready {
                detail: format.label.to_owned(),
            },
        }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>, AgentError> {
        let endpoint = self.endpoint()?;
        models_for(&self.profile, self.format()?, &self.http, &endpoint).await
    }

    async fn answer(&self, model: &str, question: &str) -> Result<String, AgentError> {
        let endpoint = self.endpoint()?;
        let format = &self.format()?.format;
        let transcript = vec![Turn::User(question.to_owned())];
        let reply = tokio::time::timeout(
            crate::cli::ANSWER_TIMEOUT,
            format.complete(&self.http, &endpoint, model, "", &[], &transcript),
        )
        .await
        .map_err(|_| AgentError::Protocol("the API did not answer in time".to_owned()))??
        .whole(&endpoint)?;
        Ok(reply.text.trim().to_owned())
    }

    async fn run(&self, request: RunRequest) -> Result<String, AgentError> {
        let endpoint = self.endpoint()?;
        let format = &self.format()?.format;
        run_tool_loop(
            format.as_ref(),
            &self.http,
            &endpoint,
            &self.executor,
            &self.settings,
            request,
        )
        .await
    }
}

/** Runs one request through an HTTP API, calling Dendri's tools until the
model answers without asking for more. Every API-backed provider shares it. */
pub(crate) async fn run_tool_loop(
    format: &dyn ApiFormat,
    http: &reqwest::Client,
    endpoint: &Endpoint,
    executor: &Executor,
    settings: &AgentSettings,
    request: RunRequest,
) -> Result<String, AgentError> {
    let tools: Vec<ToolDefinition> = executor
        .tools()
        .map(|tool| ToolDefinition {
            name: tool.name.to_owned(),
            description: tool.description.to_owned(),
            schema: tool.input_schema(),
        })
        .collect();
    let system = system_prompt(&settings.custom_instructions, &request.memory);
    executor.begin_run(request.cancel.clone());
    let forward = crate::provider::forward_tool_events(executor, &request);
    let mut transcript = vec![Turn::User(request.prompt.clone())];
    let outcome = loop {
        let reply = tokio::select! {
            reply = format.complete(http, endpoint, &request.model, &system, &tools, &transcript) => reply,
            () = request.cancel.cancelled() => break Err(AgentError::Cancelled),
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => break Err(error),
        };
        if let Some(usage) = &reply.usage {
            let _ = request.events.send(RunEvent::Usage(usage.clone()));
        }
        if !reply.text.trim().is_empty() {
            let _ = request.events.send(RunEvent::Text(reply.text.clone()));
        }
        // What there is of a cut answer was shown; a call that may be half there never runs.
        let Completion { text, calls, .. } = match reply.whole(endpoint) {
            Ok(reply) => reply,
            Err(error) => break Err(error),
        };
        if calls.is_empty() {
            break Ok(text);
        }
        transcript.push(Turn::Assistant {
            text,
            calls: calls.clone(),
        });
        let mut results = Vec::with_capacity(calls.len());
        for call in calls {
            let result = match executor.call(&call.name, call.arguments.clone()).await {
                Ok(output) => ToolResult {
                    call_id: call.id,
                    text: output.text,
                    is_error: false,
                    image: output.image,
                },
                Err(AgentError::Cancelled) => break,
                Err(error) => ToolResult {
                    call_id: call.id,
                    text: error.to_string(),
                    is_error: true,
                    image: None,
                },
            };
            results.push(result);
        }
        if request.cancel.is_cancelled() {
            break Err(AgentError::Cancelled);
        }
        transcript.push(Turn::Results(results));
    };
    forward.abort();
    outcome
}
