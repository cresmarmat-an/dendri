/*!
    Anthropic Messages API. Models come from `GET /v1/models`; screenshots go
    back inside tool results, which this API supports directly.
*/

use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::api::{
    check, join, ApiFormat, ApiFormatEntry, Completion, Endpoint, ToolCall, ToolDefinition, Turn,
    WithUserHeaders,
};
use crate::provider::ModelInfo;
use crate::AgentError;

const API_VERSION: &str = "2023-06-01";
/// Upper bound on reply length per turn; tool calls are short, so this is generous.
const MAX_TOKENS: u32 = 4096;

pub fn register() -> ApiFormatEntry {
    ApiFormatEntry {
        id: "anthropic-messages",
        label: "Anthropic (Messages)",
        default_base_url: "https://api.anthropic.com",
        key_hint: "Anthropic keys are created in the Claude Console.",
        format: Box::new(AnthropicMessages),
    }
}

struct AnthropicMessages;

fn messages(transcript: &[Turn]) -> Vec<Value> {
    transcript
        .iter()
        .map(|turn| match turn {
            Turn::User(text) => json!({ "role": "user", "content": text }),
            Turn::Assistant { text, calls } => {
                let mut content = Vec::new();
                if !text.trim().is_empty() {
                    content.push(json!({ "type": "text", "text": text }));
                }
                content.extend(
                    calls.iter().map(|call| json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": call.arguments })),
                );
                json!({ "role": "assistant", "content": content })
            }
            Turn::Results(results) => {
                let content: Vec<Value> = results
                    .iter()
                    .map(|result| {
                        let mut parts = vec![json!({ "type": "text", "text": result.text })];
                        if let Some((bytes, mime)) = &result.image {
                            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                            parts.push(json!({ "type": "image", "source": { "type": "base64", "media_type": mime, "data": data } }));
                        }
                        json!({ "type": "tool_result", "tool_use_id": result.call_id, "content": parts, "is_error": result.is_error })
                    })
                    .collect();
                json!({ "role": "user", "content": content })
            }
        })
        .collect()
}

fn parse_reply(service: &str, body: &Value) -> Result<(String, Vec<ToolCall>), AgentError> {
    let blocks = body
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AgentError::Protocol(format!("{service} sent no content")))?;
    let mut text = String::new();
    let mut calls = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => text.push_str(
                block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            Some("tool_use") => {
                let (Some(id), Some(name)) = (
                    block.get("id").and_then(Value::as_str),
                    block.get("name").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let arguments = block.get("input").cloned().unwrap_or_else(|| json!({}));
                calls.push(ToolCall {
                    extra: None,
                    id: id.to_owned(),
                    name: name.to_owned(),
                    arguments,
                });
            }
            _ => {}
        }
    }
    Ok((text, calls))
}

#[async_trait]
impl ApiFormat for AnthropicMessages {
    async fn models(
        &self,
        http: &reqwest::Client,
        endpoint: &Endpoint,
    ) -> Result<Vec<ModelInfo>, AgentError> {
        let response = http
            .get(join(&endpoint.base_url, "v1/models"))
            .header("x-api-key", &endpoint.key)
            .header("anthropic-version", API_VERSION)
            .with_user_headers(endpoint)
            .send()
            .await?;
        let body: Value = check(endpoint, response).await?.json().await?;
        Ok(body
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| {
                let id = model.get("id").and_then(Value::as_str)?.to_owned();
                let label = model
                    .get("display_name")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_owned();
                Some(ModelInfo {
                    id,
                    label,
                    description: String::new(),
                })
            })
            .collect())
    }

    async fn complete(
        &self,
        http: &reqwest::Client,
        endpoint: &Endpoint,
        model: &str,
        system: &str,
        tools: &[ToolDefinition],
        transcript: &[Turn],
    ) -> Result<Completion, AgentError> {
        let tools: Vec<Value> = tools
            .iter()
            .map(|tool| json!({ "name": tool.name, "description": tool.description, "input_schema": tool.schema }))
            .collect();
        let body = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "system": system,
            "tools": tools,
            "messages": messages(transcript)
        });
        let response = http
            .post(join(&endpoint.base_url, "v1/messages"))
            .header("x-api-key", &endpoint.key)
            .header("anthropic-version", API_VERSION)
            .with_user_headers(endpoint)
            .json(&body)
            .send()
            .await?;
        let response = check(endpoint, response).await?;
        let usage = crate::usage::from_anthropic_headers(response.headers());
        let reply: Value = response.json().await?;
        let (text, calls) = parse_reply(&endpoint.service, &reply)?;
        Ok(Completion {
            text,
            calls,
            usage,
            cut_short: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ToolResult;

    #[test]
    fn screenshots_stay_inside_tool_results() {
        let transcript = vec![Turn::Results(vec![ToolResult {
            call_id: "t1".into(),
            text: "shot".into(),
            is_error: false,
            image: Some((vec![9], "image/jpeg")),
        }])];
        let list = messages(&transcript);
        assert_eq!(list[0]["content"][0]["type"], "tool_result");
        assert_eq!(
            list[0]["content"][0]["content"][1]["source"]["media_type"],
            "image/jpeg"
        );
    }

    #[test]
    fn replies_split_into_text_and_calls() {
        let body = json!({ "content": [
            { "type": "text", "text": "On it." },
            { "type": "tool_use", "id": "u1", "name": "screenshot", "input": {} }
        ] });
        let (text, calls) = parse_reply("Anthropic", &body).unwrap();
        assert_eq!(text, "On it.");
        assert_eq!(calls[0].name, "screenshot");
    }
}
