/*!
    OpenAI-compatible Chat Completions. Works with OpenAI and the many services
    and local servers that copy its API. Models come from `GET /models`.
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

const SERVICE: &str = "OpenAI-compatible API";

pub fn register() -> ApiFormatEntry {
    ApiFormatEntry {
        id: "openai-chat",
        label: "OpenAI-compatible (Chat Completions)",
        default_base_url: "https://api.openai.com/v1",
        key_hint: "OpenAI keys are created at platform.openai.com; other services issue their own.",
        format: Box::new(OpenAiChat),
    }
}

struct OpenAiChat;

fn data_url(bytes: &[u8], mime: &str) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// A field services add to a tool call and expect back with it.
const EXTRA: &str = "extra_content";

/// A call as the service sent it, so the next request shows the model its own words.
fn sent_back(call: &ToolCall) -> Value {
    let mut sent = json!({
        "id": call.id,
        "type": "function",
        "function": { "name": call.name, "arguments": call.arguments.to_string() }
    });
    if let Some(extra) = &call.extra {
        sent[EXTRA] = extra.clone();
    }
    sent
}

/// Chat Completions tool messages carry text only, so screenshots follow as a user message.
fn messages(system: &str, transcript: &[Turn]) -> Vec<Value> {
    let mut list = vec![json!({ "role": "system", "content": system })];
    for turn in transcript {
        match turn {
            Turn::User(text) => list.push(json!({ "role": "user", "content": text })),
            Turn::Assistant { text, calls } => {
                let tool_calls: Vec<Value> = calls.iter().map(sent_back).collect();
                let mut message = json!({ "role": "assistant", "content": text });
                if !tool_calls.is_empty() {
                    message["tool_calls"] = Value::Array(tool_calls);
                }
                list.push(message);
            }
            Turn::Results(results) => {
                let mut images = Vec::new();
                for result in results {
                    let prefix = if result.is_error { "Error: " } else { "" };
                    list.push(json!({ "role": "tool", "tool_call_id": result.call_id, "content": format!("{prefix}{}", result.text) }));
                    if let Some((bytes, mime)) = &result.image {
                        images.push(json!({ "type": "image_url", "image_url": { "url": data_url(bytes, mime) } }));
                    }
                }
                if !images.is_empty() {
                    let mut content = vec![
                        json!({ "type": "text", "text": "Screenshot from the last tool call." }),
                    ];
                    content.extend(images);
                    list.push(json!({ "role": "user", "content": content }));
                }
            }
        }
    }
    list
}

fn parse_reply(body: &Value) -> Result<(String, Vec<ToolCall>), AgentError> {
    let message = body
        .pointer("/choices/0/message")
        .ok_or_else(|| AgentError::Protocol(format!("{SERVICE} sent no message")))?;
    let text = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|call| {
            let id = call.get("id").and_then(Value::as_str)?.to_owned();
            let name = call
                .pointer("/function/name")
                .and_then(Value::as_str)?
                .to_owned();
            let raw = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let arguments = serde_json::from_str(raw).unwrap_or_else(|_| json!({}));
            Some(ToolCall {
                id,
                name,
                arguments,
                extra: call.get(EXTRA).filter(|extra| !extra.is_null()).cloned(),
            })
        })
        .collect();
    Ok((text, calls))
}

#[async_trait]
impl ApiFormat for OpenAiChat {
    async fn models(
        &self,
        http: &reqwest::Client,
        endpoint: &Endpoint,
    ) -> Result<Vec<ModelInfo>, AgentError> {
        let response = http
            .get(join(&endpoint.base_url, "models"))
            .bearer_auth(&endpoint.key)
            .with_user_headers(endpoint)
            .send()
            .await?;
        let body: Value = check(SERVICE, response).await?.json().await?;
        let mut models: Vec<ModelInfo> = body
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("id").and_then(Value::as_str))
            .map(|id| ModelInfo {
                id: id.to_owned(),
                label: id.to_owned(),
                description: String::new(),
            })
            .collect();
        models.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(models)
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
            .map(|tool| json!({
                "type": "function",
                "function": { "name": tool.name, "description": tool.description, "parameters": tool.schema }
            }))
            .collect();
        let body =
            json!({ "model": model, "messages": messages(system, transcript), "tools": tools });
        let response = http
            .post(join(&endpoint.base_url, "chat/completions"))
            .bearer_auth(&endpoint.key)
            .with_user_headers(endpoint)
            .json(&body)
            .send()
            .await?;
        let response = check(SERVICE, response).await?;
        let usage =
            crate::usage::from_openai_headers(response.headers(), std::time::SystemTime::now());
        let reply: Value = response.json().await?;
        let (text, calls) = parse_reply(&reply)?;
        Ok(Completion { text, calls, usage })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ToolResult;

    #[test]
    fn screenshots_follow_tool_results_as_user_images() {
        let transcript = vec![
            Turn::User("hi".into()),
            Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "screenshot".into(),
                    arguments: json!({}),
                    extra: None,
                }],
            },
            Turn::Results(vec![ToolResult {
                call_id: "c1".into(),
                text: "ok".into(),
                is_error: false,
                image: Some((vec![1, 2], "image/png")),
            }]),
        ];
        let list = messages("sys", &transcript);
        assert_eq!(list.len(), 5);
        assert_eq!(list[3]["role"], "tool");
        assert_eq!(list[4]["role"], "user");
        assert!(list[4]["content"][1]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
    }

    #[test]
    fn a_signed_thought_goes_back_with_its_call_and_nothing_is_added_to_others() {
        let signed = json!({ "google": { "thought_signature": "c2lnbmVk" } });
        let body = json!({ "choices": [{ "message": { "content": null, "tool_calls": [
            { "id": "a", "extra_content": signed, "function": { "name": "click", "arguments": "{}" } },
            { "id": "b", "extra_content": null, "function": { "name": "wait", "arguments": "{}" } }
        ] } }] });
        let (text, calls) = parse_reply(&body).expect("a reply");
        let list = messages("sys", &[Turn::Assistant { text, calls }]);
        assert_eq!(list[1]["tool_calls"][0]["extra_content"], signed);
        assert_eq!(list[1]["tool_calls"][1].get("extra_content"), None);
    }

    #[test]
    fn tool_calls_parse_with_bad_arguments_tolerated() {
        let body = json!({ "choices": [{ "message": { "content": null, "tool_calls": [
            { "id": "a", "function": { "name": "click", "arguments": "{\"x\":1,\"y\":2}" } },
            { "id": "b", "function": { "name": "wait", "arguments": "not json" } }
        ] } }] });
        let (text, calls) = parse_reply(&body).unwrap();
        assert!(text.is_empty());
        assert_eq!(calls[0].arguments, json!({ "x": 1, "y": 2 }));
        assert_eq!(calls[1].arguments, json!({}));
    }
}
