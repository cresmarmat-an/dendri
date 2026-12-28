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
use crate::refusal::{Refusal, LIMIT_FIELD};
use crate::AgentError;

/** Fewest tokens worth asking for once credits run low: room for a short
answer or a few tool calls. With less, the user hears about the credits instead. */
const LEAST_ANSWER: u32 = 1024;
/// Why an answer ended when it reached its cap.
const CUT_BY_LIMIT: &str = "length";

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

fn parse_reply(service: &str, body: &Value) -> Result<(String, Vec<ToolCall>), AgentError> {
    if let Some(refusal) = Refusal::inside(service, body) {
        tracing::warn!(?refusal, "the API reported a failure in its reply");
        return Err(AgentError::Refused(refusal));
    }
    let message = body
        .pointer("/choices/0/message")
        .ok_or_else(|| AgentError::Protocol(format!("{service} sent no message")))?;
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

/// Sends one request for the model's next turn.
async fn send(
    http: &reqwest::Client,
    endpoint: &Endpoint,
    body: &Value,
) -> Result<reqwest::Response, AgentError> {
    let response = http
        .post(join(&endpoint.base_url, "chat/completions"))
        .bearer_auth(&endpoint.key)
        .with_user_headers(endpoint)
        .json(body)
        .send()
        .await?;
    check(endpoint, response).await
}

/** How long an answer to ask for after a refusal, when the service holds
credits for the longest answer the model could give and the user's credits
cover a shorter one. */
fn shorter_answer(error: &AgentError) -> Option<u32> {
    let AgentError::Refused(refusal) = error else {
        return None;
    };
    refusal
        .affordable()
        .filter(|tokens| *tokens >= LEAST_ANSWER)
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
        let body: Value = check(endpoint, response).await?.json().await?;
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
        let mut body =
            json!({ "model": model, "messages": messages(system, transcript), "tools": tools });
        let response = match send(http, endpoint, &body).await {
            Err(error) => {
                let Some(tokens) = shorter_answer(&error) else {
                    return Err(error);
                };
                tracing::info!(tokens, "asking for an answer the credits cover");
                body[LIMIT_FIELD] = json!(tokens);
                send(http, endpoint, &body).await?
            }
            Ok(response) => response,
        };
        let usage =
            crate::usage::from_openai_headers(response.headers(), std::time::SystemTime::now());
        let reply: Value = response.json().await?;
        let (text, calls) = parse_reply(&endpoint.service, &reply)?;
        let ended = reply
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str);
        Ok(Completion {
            text,
            calls,
            usage,
            cut_short: body.get(LIMIT_FIELD).is_some() && ended == Some(CUT_BY_LIMIT),
        })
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
        let (text, calls) = parse_reply("OpenAI", &body).expect("a reply");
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
        let (text, calls) = parse_reply("OpenAI", &body).unwrap();
        assert!(text.is_empty());
        assert_eq!(calls[0].arguments, json!({ "x": 1, "y": 2 }));
        assert_eq!(calls[1].arguments, json!({}));
    }

    /// OpenRouter's refusal of an answer that could cost more than the credits left.
    fn over_budget(covered: u32) -> (u16, Value) {
        let message = format!("This request requires more credits, or fewer max_tokens. You requested up to 65536 tokens, but can only afford {covered}.");
        (402, json!({ "error": { "message": message, "code": 402 } }))
    }

    fn answered(text: &str, ended: &str) -> (u16, Value) {
        (
            200,
            json!({ "choices": [{ "message": { "content": text }, "finish_reason": ended }] }),
        )
    }

    /** Asks a service that gives `replies` in turn, one for each request. Returns
    what came of it and the bodies the service was sent. */
    async fn asked(replies: Vec<(u16, Value)>) -> (Result<Completion, AgentError>, Vec<Value>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        let service = tokio::spawn(async move {
            let mut bodies = Vec::new();
            for (status, reply) in replies {
                let (stream, _) = listener.accept().await.expect("a request");
                bodies.push(serve(stream, status, &reply.to_string()).await);
            }
            bodies
        });
        let endpoint = Endpoint {
            service: "OpenRouter".into(),
            base_url: format!("http://127.0.0.1:{port}/v1"),
            key: "key".into(),
            headers: Vec::new(),
        };
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("a client");
        let question = [Turn::User("hi".into())];
        let outcome = OpenAiChat
            .complete(&http, &endpoint, "model", "", &[], &question)
            .await
            .and_then(|reply| reply.whole(&endpoint));
        (outcome, service.await.expect("the service ends"))
    }

    /// Answers one request and returns the body it came with.
    async fn serve(mut stream: tokio::net::TcpStream, status: u16, reply: &str) -> Value {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut request = Vec::new();
        let body = loop {
            let mut chunk = [0; 4096];
            let read = stream.read(&mut chunk).await.expect("a request");
            assert!(read > 0, "the request ended early");
            request.extend_from_slice(&chunk[..read]);
            let text = String::from_utf8_lossy(&request);
            let body = text
                .split_once("\r\n\r\n")
                .and_then(|(_, body)| serde_json::from_str(body).ok());
            if let Some(body) = body {
                break body;
            }
        };
        let head = format!(
            "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            reply.len()
        );
        stream
            .write_all(format!("{head}{reply}").as_bytes())
            .await
            .expect("the reply is sent");
        body
    }

    #[tokio::test]
    async fn an_answer_the_credits_cover_is_asked_for_after_a_refusal() {
        let (reply, bodies) = asked(vec![over_budget(9411), answered("Hello", "stop")]).await;
        assert_eq!(reply.expect("an answer").text, "Hello");
        assert_eq!(bodies.len(), 2);
        assert_eq!(bodies[0].get(LIMIT_FIELD), None);
        assert_eq!(bodies[1][LIMIT_FIELD], 9411);
        assert_eq!(bodies[1]["messages"], bodies[0]["messages"]);
    }

    #[tokio::test]
    async fn nothing_is_capped_while_the_credits_last() {
        let (reply, bodies) = asked(vec![answered("Hello", "length")]).await;
        assert_eq!(reply.expect("an answer").text, "Hello");
        assert_eq!(bodies[0].get(LIMIT_FIELD), None);
    }

    #[tokio::test]
    async fn too_few_credits_for_a_useful_answer_are_not_spent() {
        let (reply, bodies) = asked(vec![over_budget(LEAST_ANSWER - 1)]).await;
        assert!(matches!(reply, Err(AgentError::Refused(_))));
        assert_eq!(bodies.len(), 1);
    }

    #[tokio::test]
    async fn a_second_refusal_is_final() {
        let (reply, bodies) = asked(vec![over_budget(9411), over_budget(9000)]).await;
        assert!(matches!(reply, Err(AgentError::Refused(_))));
        assert_eq!(bodies.len(), 2);
    }

    #[tokio::test]
    async fn an_answer_that_stops_with_the_credits_says_so() {
        let (reply, _) = asked(vec![over_budget(2000), answered("Half an", "length")]).await;
        let problem = reply.expect_err("the answer is not whole");
        assert!(matches!(&problem, AgentError::CutShort { service } if service == "OpenRouter"));
    }
}
