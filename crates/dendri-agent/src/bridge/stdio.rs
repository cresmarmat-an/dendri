use std::path::Path;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

use super::protocol::{BridgeFile, Request, Response};
use super::SERVER_NAME;
use crate::AgentError;

/// MCP version used when the client does not name one.
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const METHOD_NOT_FOUND: i64 = -32601;
const INTERNAL_ERROR: i64 = -32603;

struct Link {
    reader: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
    next_id: u64,
}

impl Link {
    async fn open(bridge_file: &Path) -> Result<Self, AgentError> {
        let file: BridgeFile =
            serde_json::from_slice(&std::fs::read(bridge_file).map_err(|error| {
                AgentError::Protocol(format!(
                    "Dendri is not running ({}: {error})",
                    bridge_file.display()
                ))
            })?)?;
        let stream = TcpStream::connect(("127.0.0.1", file.port)).await?;
        let (reader, writer) = stream.into_split();
        let mut link = Self {
            reader: BufReader::new(reader).lines(),
            writer,
            next_id: 1,
        };
        match link.exchange(&Request::Hello { token: file.token }).await? {
            Response::Welcome => Ok(link),
            Response::Refused { reason } => Err(AgentError::Protocol(reason)),
            other => Err(AgentError::Protocol(format!(
                "unexpected greeting {other:?}"
            ))),
        }
    }

    async fn exchange(&mut self, request: &Request) -> Result<Response, AgentError> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        self.writer.write_all(&line).await?;
        let reply = self
            .reader
            .next_line()
            .await?
            .ok_or_else(|| AgentError::Protocol("Dendri closed the bridge".into()))?;
        Ok(serde_json::from_str(&reply)?)
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// Runs the MCP stdio server until stdin closes. Used by the `dendri-bridge` program.
pub async fn run_stdio(bridge_file: &Path) -> Result<(), AgentError> {
    let mut link: Option<Link> = None;
    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = stdin.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!("ignoring a line that is not JSON: {error}");
                continue;
            }
        };
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let reply = match handle(method, &params, &mut link, bridge_file).await {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, text)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })
            }
        };
        let mut bytes = serde_json::to_vec(&reply)?;
        bytes.push(b'\n');
        stdout.write_all(&bytes).await?;
        stdout.flush().await?;
    }
    Ok(())
}

async fn connected<'a>(
    link: &'a mut Option<Link>,
    bridge_file: &Path,
) -> Result<&'a mut Link, AgentError> {
    if link.is_none() {
        *link = Some(Link::open(bridge_file).await?);
    }
    link.as_mut()
        .ok_or_else(|| AgentError::Protocol("bridge link missing".into()))
}

async fn handle(
    method: &str,
    params: &Value,
    link: &mut Option<Link>,
    bridge_file: &Path,
) -> Result<Value, (i64, String)> {
    let internal = |error: AgentError| (INTERNAL_ERROR, error.to_string());
    match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") }
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            let open = connected(link, bridge_file).await.map_err(internal)?;
            let id = open.id();
            match open.exchange(&Request::List { id }).await {
                Ok(Response::Tools { tools, .. }) => Ok(json!({
                    "tools": tools.into_iter().map(|tool| json!({
                        "name": tool.name, "description": tool.description, "inputSchema": tool.schema
                    })).collect::<Vec<_>>()
                })),
                Ok(other) => Err((INTERNAL_ERROR, format!("unexpected reply {other:?}"))),
                Err(error) => {
                    *link = None;
                    Err(internal(error))
                }
            }
        }
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let open = connected(link, bridge_file).await.map_err(internal)?;
            let id = open.id();
            match open
                .exchange(&Request::Call {
                    id,
                    name,
                    arguments,
                })
                .await
            {
                Ok(Response::Result {
                    text,
                    is_error,
                    image,
                    mime,
                    ..
                }) => {
                    let mut content = vec![json!({ "type": "text", "text": text })];
                    if let (Some(data), Some(mime)) = (image, mime) {
                        content.push(json!({ "type": "image", "data": data, "mimeType": mime }));
                    }
                    Ok(json!({ "content": content, "isError": is_error }))
                }
                Ok(other) => Err((INTERNAL_ERROR, format!("unexpected reply {other:?}"))),
                Err(error) => {
                    *link = None;
                    Err(internal(error))
                }
            }
        }
        other => Err((METHOD_NOT_FOUND, format!("method {other} is not supported"))),
    }
}
