use async_trait::async_trait;
use serde_json::Value;

use crate::provider::ModelInfo;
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

/// Turns a failed response into an error carrying the API's own message.
pub async fn check(
    service: &str,
    response: reqwest::Response,
) -> Result<reqwest::Response, AgentError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let trimmed: String = body.chars().take(500).collect();
    Err(AgentError::Api {
        service: service.to_owned(),
        status: status.as_u16(),
        body: trimmed,
    })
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
