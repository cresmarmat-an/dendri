use async_trait::async_trait;
use serde_json::Value;

use crate::provider::ModelInfo;
use crate::refusal::Refusal;
use crate::AgentError;

/// A tool as offered to an API.
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    /** What the service attached to the call beside the standard fields, sent
    back untouched with it. Gemini signs its thoughts here and refuses the
    next request without them. */
    pub extra: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub call_id: String,
    pub text: String,
    pub is_error: bool,
    /// Encoded image and its MIME type.
    pub image: Option<(Vec<u8>, &'static str)>,
}

/// A provider-neutral conversation, turned into each API's own shape by its format.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    User(String),
    Assistant { text: String, calls: Vec<ToolCall> },
    Results(Vec<ToolResult>),
}

/// Where and how to reach an API.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// What the user calls the service, for messages about it.
    pub service: String,
    pub base_url: String,
    pub key: String,
    /// Extra headers the user set, such as an organization id or a gateway's own key.
    pub headers: Vec<(String, String)>,
}

/// Adds an endpoint's extra headers to a request, after a format's own.
pub trait WithUserHeaders {
    fn with_user_headers(self, endpoint: &Endpoint) -> Self;
}

impl WithUserHeaders for reqwest::RequestBuilder {
    fn with_user_headers(self, endpoint: &Endpoint) -> Self {
        endpoint
            .headers
            .iter()
            .fold(self, |request, (name, value)| request.header(name, value))
    }
}

/// One HTTP API dialect, such as OpenAI-compatible chat completions.
#[async_trait]
pub trait ApiFormat: Send + Sync {
    async fn models(
        &self,
        http: &reqwest::Client,
        endpoint: &Endpoint,
    ) -> Result<Vec<ModelInfo>, AgentError>;

    /** Sends the conversation and returns the model's next turn, with how much
    of the API's limits is used when its reply says. */
    async fn complete(
        &self,
        http: &reqwest::Client,
        endpoint: &Endpoint,
        model: &str,
        system: &str,
        tools: &[ToolDefinition],
        transcript: &[Turn],
    ) -> Result<Completion, AgentError>;
}

/// The model's next turn and what the API said about its limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub usage: Option<crate::usage::Usage>,
    /** The answer was held to what the user's credits cover and stops at that,
    so its last words or calls may be half there. */
    pub cut_short: bool,
}

impl Completion {
    /// The answer, unless the user's credits ended it early.
    pub fn whole(self, endpoint: &Endpoint) -> Result<Self, AgentError> {
        if self.cut_short {
            return Err(AgentError::CutShort {
                service: endpoint.service.clone(),
            });
        }
        Ok(self)
    }
}

/// One file under `api_formats/`.
pub struct ApiFormatEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub default_base_url: &'static str,
    /// Where users get a key, shown next to the key field.
    pub key_hint: &'static str,
    pub format: Box<dyn ApiFormat>,
}

/// Most of a refusal written to the log, in characters.
const LOGGED: usize = 4000;

/// Turns a failed response into a refusal in plain words. The log gets the whole reply.
pub async fn check(
    endpoint: &Endpoint,
    response: reqwest::Response,
) -> Result<reqwest::Response, AgentError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let headers = response.headers().clone();
    let body = response.text().await.unwrap_or_default();
    let service = &endpoint.service;
    let logged: String = body.chars().take(LOGGED).collect();
    tracing::warn!(service, %status, body = logged, "the API refused a request");
    Err(AgentError::Refused(Refusal::read(
        service,
        status.as_u16(),
        &headers,
        &body,
    )))
}

/// Joins a base URL and a path without doubling or dropping slashes.
pub fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn urls_join_cleanly() {
        assert_eq!(
            join("https://api.example.com/v1/", "/models"),
            "https://api.example.com/v1/models"
        );
        assert_eq!(
            join("https://api.example.com", "v1/models"),
            "https://api.example.com/v1/models"
        );
    }
}
