use std::path::{Path, PathBuf};

use base64::Engine as _;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use super::protocol::{BridgeFile, Request, Response, ToolEntry};
use crate::executor::Executor;
use crate::AgentError;

/// Bytes of randomness in the connection token.
const TOKEN_BYTES: usize = 32;

/// Dendri's end of the bridge. Dropping it stops listening and removes `bridge.json`.
pub struct BridgeServer {
    file: PathBuf,
    task: JoinHandle<()>,
}

impl BridgeServer {
    pub async fn start(executor: Executor, bridge_file: &Path) -> Result<Self, AgentError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let token = new_token()?;
        write_private(
            bridge_file,
            &serde_json::to_vec(&BridgeFile {
                port,
                token: token.clone(),
            })?,
        )?;
        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let executor = executor.clone();
                        let token = token.clone();
                        tokio::spawn(async move {
                            if let Err(error) = serve(stream, executor, &token).await {
                                tracing::debug!("bridge connection ended: {error}");
                            }
                        });
                    }
                    Err(error) => tracing::warn!("bridge accept failed: {error}"),
                }
            }
        });
        Ok(Self {
            file: bridge_file.to_owned(),
            task,
        })
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.file);
    }
}

fn new_token() -> Result<String, AgentError> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|error| AgentError::Protocol(format!("no system randomness: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), AgentError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Constant-time comparison so the token cannot be guessed byte by byte.
fn same_token(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

async fn send(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    response: &Response,
) -> Result<(), AgentError> {
    let mut line = serde_json::to_vec(response)?;
    line.push(b'\n');
    writer.write_all(&line).await?;
    Ok(())
}

async fn serve(stream: TcpStream, executor: Executor, token: &str) -> Result<(), AgentError> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let Some(first) = lines.next_line().await? else {
        return Ok(());
    };
    match serde_json::from_str::<Request>(&first) {
        Ok(Request::Hello { token: given }) if same_token(&given, token) => {
            send(&mut writer, &Response::Welcome).await?
        }
        _ => {
            return send(
                &mut writer,
                &Response::Refused {
                    reason: "Dendri did not recognize this bridge".into(),
                },
            )
            .await;
        }
    }
    while let Some(line) = lines.next_line().await? {
        let response = match serde_json::from_str::<Request>(&line)? {
            Request::Hello { .. } => continue,
            Request::List { id } => Response::Tools {
                id,
                tools: tool_entries(&executor),
            },
            Request::Call {
                id,
                name,
                arguments,
            } => result(id, executor.call(&name, arguments).await),
        };
        send(&mut writer, &response).await?;
    }
    Ok(())
}

fn tool_entries(executor: &Executor) -> Vec<ToolEntry> {
    executor
        .tools()
        .map(|tool| ToolEntry {
            name: tool.name.to_owned(),
            description: tool.description.to_owned(),
            schema: tool.input_schema(),
        })
        .collect()
}

fn result(id: u64, outcome: Result<crate::ToolOutput, AgentError>) -> Response {
    match outcome {
        Ok(output) => {
            let (image, mime) = match output.image {
                Some((bytes, mime)) => (
                    Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
                    Some(mime.to_owned()),
                ),
                None => (None, None),
            };
            Response::Result {
                id,
                text: output.text,
                is_error: false,
                image,
                mime,
            }
        }
        Err(error) => Response::Result {
            id,
            text: error.to_string(),
            is_error: true,
            image: None,
            mime: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_and_compared_exactly() {
        let token = new_token().unwrap();
        assert_eq!(token.len(), TOKEN_BYTES * 2);
        assert!(same_token(&token, &token));
        assert!(!same_token(&token[1..], &token));
        assert!(!same_token("a", "b"));
    }
}
