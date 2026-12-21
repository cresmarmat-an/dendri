/*!
    Shared plumbing for CLI providers: finding the program, starting it without a
    console window, feeding stdin and reading stdout line by line, and stopping it
    when the user cancels.
*/

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use tokio::sync::mpsc::UnboundedSender;

use crate::provider::RunEvent;
use crate::settings::AgentSettings;
use crate::AgentError;

/// How long listing models may take before giving up.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(25);

/// The program for a provider: the path saved in settings, or the first match on PATH.
pub fn resolve(
    settings: &AgentSettings,
    provider_id: &str,
    program: &str,
) -> Result<PathBuf, AgentError> {
    if let Some(custom) = settings
        .cli_paths
        .get(provider_id)
        .filter(|path| !path.trim().is_empty())
    {
        let path = PathBuf::from(custom.trim());
        return if path.exists() {
            Ok(path)
        } else {
            Err(AgentError::CliMissing {
                name: custom.clone(),
            })
        };
    }
    which::which(program).map_err(|_| AgentError::CliMissing {
        name: program.to_owned(),
    })
}

/// A command with piped stdio and no console window.
pub fn command(program: &Path, args: &[&str], working_dir: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: keep a console from flashing up behind the UI.
        command.creation_flags(0x0800_0000);
    }
    command
}

fn name_of(program: &Path) -> String {
    program.file_stem().map_or_else(
        || program.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

pub fn failure(program: &Path, detail: impl Into<String>) -> AgentError {
    AgentError::Cli {
        program: name_of(program),
        detail: detail.into(),
    }
}

/// Runs a command to the end and returns its stdout, failing on a non-zero exit.
pub async fn output(
    command: Command,
    program: &Path,
    stdin: Option<&str>,
) -> Result<String, AgentError> {
    output_within(command, program, stdin, LIST_TIMEOUT).await
}

/// Longest a plain question to a program may take, such as summing up older conversation.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

/// Like `output`, but gives the program up to `limit` and stops it after that.
pub async fn output_within(
    mut command: Command,
    program: &Path,
    stdin: Option<&str>,
    limit: Duration,
) -> Result<String, AgentError> {
    let mut child = command
        .spawn()
        .map_err(|error| failure(program, error.to_string()))?;
    write_stdin(&mut child, stdin).await?;
    let result = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_| failure(program, "timed out"))?
        .map_err(|error| failure(program, error.to_string()))?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        return Err(failure(program, last_lines(&stderr)));
    }
    Ok(String::from_utf8_lossy(&result.stdout).into_owned())
}

async fn write_stdin(child: &mut Child, stdin: Option<&str>) -> Result<(), AgentError> {
    let Some(mut pipe) = child.stdin.take() else {
        return Ok(());
    };
    if let Some(text) = stdin {
        pipe.write_all(text.as_bytes()).await?;
    }
    drop(pipe);
    Ok(())
}

/// How long to keep reading output after the program exits, for lines still in the pipe.
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(2);

/// What a line handler wants next from a running program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// The program has said all it will say; close its stdin so it can exit.
    EndInput,
}

/**
    Starts a command, writes `stdin` and closes it, and hands each stdout line to
    `on_line` until the program exits. On success returns the last lines it wrote
    to stderr, which explain a run that ended without a reply.
*/
pub async fn stream_lines(
    command: Command,
    program: &Path,
    stdin: &str,
    cancel: &CancellationToken,
    mut on_line: impl FnMut(&str),
) -> Result<String, AgentError> {
    let session = Session {
        input: stdin,
        keep_input_open: false,
    };
    stream_session(command, program, session, cancel, |line| {
        on_line(line);
        Flow::Continue
    })
    .await
}

/// The first input of a session and whether stdin stays open after it.
pub struct Session<'a> {
    pub input: &'a str,
    /** Some programs end their session as soon as stdin closes, so it stays open
    until the line handler returns `Flow::EndInput`. */
    pub keep_input_open: bool,
}

/**
    Like `stream_lines`, but the line handler decides when stdin closes. Reading
    stops when stdout closes or shortly after the program exits, whichever comes
    first, so a helper that inherited the pipe cannot keep the run open.
*/
pub async fn stream_session(
    command: Command,
    program: &Path,
    session: Session<'_>,
    cancel: &CancellationToken,
    on_line: impl FnMut(&str) -> Flow,
) -> Result<String, AgentError> {
    let child = spawn(command, program)?;
    stream_child(child, program, session, cancel, on_line).await
}

/// Starts a program for a run, logging how it was started.
pub fn spawn(mut command: Command, program: &Path) -> Result<Child, AgentError> {
    let args: Vec<String> = command
        .as_std()
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    tracing::info!(program = %program.display(), ?args, "starting a program");
    command
        .spawn()
        .map_err(|error| failure(program, error.to_string()))
}

/** Like `stream_session`, for a program that is already running, such as one
started ahead of time so a request does not wait for it to start. */
pub async fn stream_child(
    mut child: Child,
    program: &Path,
    session: Session<'_>,
    cancel: &CancellationToken,
    mut on_line: impl FnMut(&str) -> Flow,
) -> Result<String, AgentError> {
    let mut input = child.stdin.take();
    if let Some(pipe) = input.as_mut() {
        pipe.write_all(session.input.as_bytes()).await?;
        pipe.flush().await?;
    }
    if !session.keep_input_open {
        input = None;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| failure(program, "no stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| failure(program, "no stderr"))?;
    let stderr_task = tokio::spawn(async move {
        let mut collected = String::new();
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            collected.push_str(&line);
            collected.push('\n');
        }
        collected
    });
    let mut lines = BufReader::new(stdout).lines();
    let mut exited = None;
    loop {
        let line = if exited.is_some() {
            match tokio::time::timeout(DRAIN_AFTER_EXIT, lines.next_line()).await {
                Ok(line) => line?,
                Err(_) => None,
            }
        } else {
            tokio::select! {
                () = cancel.cancelled() => {
                    let _ = child.kill().await;
                    stderr_task.abort();
                    return Err(AgentError::Cancelled);
                }
                status = child.wait() => {
                    exited = Some(status?);
                    continue;
                }
                line = lines.next_line() => line?,
            }
        };
        let Some(line) = line else {
            break;
        };
        if on_line(&line) == Flow::EndInput {
            input = None;
        }
    }
    drop(input);
    let status = match exited {
        Some(status) => status,
        None => child.wait().await?,
    };
    let stderr = match tokio::time::timeout(DRAIN_AFTER_EXIT, stderr_task).await {
        Ok(Ok(text)) => text,
        _ => String::new(),
    };
    tracing::info!(program = %program.display(), %status, stderr = %stderr.trim(), "run ended");
    if status.success() {
        Ok(tail(&stderr))
    } else {
        Err(failure(program, last_lines(&stderr)))
    }
}

/// The last few non-empty stderr lines joined, or nothing when there were none.
fn tail(text: &str) -> String {
    if text.trim().is_empty() {
        String::new()
    } else {
        last_lines(text)
    }
}

/**
    Turns a finished stream into the run's result: a failure the program reported
    in its output wins, and whatever it wrote to stderr goes to the UI as a warning.
*/
pub fn settle(
    program: &Path,
    events: &UnboundedSender<RunEvent>,
    streamed: Result<String, AgentError>,
    reported: Option<String>,
    reply: String,
) -> Result<String, AgentError> {
    let stderr = streamed?;
    if let Some(detail) = reported {
        return Err(failure(program, detail));
    }
    if !stderr.is_empty() {
        let _ = events.send(RunEvent::Warning(format!("{}: {stderr}", name_of(program))));
    }
    Ok(reply)
}

/**
    A program started ahead of time for the next request, already loaded and
    waiting on stdin, so a request starts at once instead of waiting for it to
    start. One is kept per provider, for the model it was started with, and
    replaced after `keep_for` unused so a change to the program or its sign-in
    since then is picked up.
*/
pub struct WarmSlot {
    slot: tokio::sync::Mutex<Option<Warm>>,
    keep_for: Duration,
}

struct Warm {
    child: Child,
    /// What it was started for, such as the model; a request for anything else starts afresh.
    key: String,
    started: Instant,
}

impl Warm {
    fn ready_for(&mut self, key: &str, keep_for: Duration) -> bool {
        self.key == key
            && self.started.elapsed() < keep_for
            && matches!(self.child.try_wait(), Ok(None))
    }
}

impl WarmSlot {
    pub fn new(keep_for: Duration) -> Self {
        Self {
            slot: tokio::sync::Mutex::new(None),
            keep_for,
        }
    }

    /** The program started ahead for `key` when it is still good, else one
    from `start`. A stale one is dropped, which ends its process. */
    pub async fn take(
        &self,
        key: &str,
        start: impl FnOnce() -> Result<Child, AgentError>,
    ) -> Result<Child, AgentError> {
        let taken = self.slot.lock().await.take();
        if let Some(mut warm) = taken {
            if warm.ready_for(key, self.keep_for) {
                tracing::info!(
                    waited_ms = warm.started.elapsed().as_millis(),
                    "using a program started ahead of time"
                );
                return Ok(warm.child);
            }
        }
        start()
    }

    /// Starts a program for `key` unless one is already waiting for it.
    pub async fn fill(&self, key: &str, start: impl FnOnce() -> Result<Child, AgentError>) {
        let mut slot = self.slot.lock().await;
        if slot
            .as_mut()
            .is_some_and(|warm| warm.ready_for(key, self.keep_for))
        {
            return;
        }
        match start() {
            Ok(child) => {
                *slot = Some(Warm {
                    child,
                    key: key.to_owned(),
                    started: Instant::now(),
                });
            }
            Err(error) => tracing::warn!(%error, "could not start a program ahead of time"),
        }
    }
}

/**
    A program started to answer one question: requests go in on stdin and the
    answer is picked out of stdout line by line. Its stderr is read on the
    side, because a program that fills an unread stderr pipe stops until
    someone reads it, which looks like a program that never answers. What it
    wrote there explains an answer that never came.
*/
pub struct Probe {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: JoinHandle<String>,
}

impl Probe {
    pub fn start(program: &Path, args: &[&str], working_dir: &Path) -> Result<Self, AgentError> {
        let mut child = command(program, args, working_dir)
            .spawn()
            .map_err(|error| failure(program, error.to_string()))?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| failure(program, "no stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| failure(program, "no stderr"))?;
        let stderr = tokio::spawn(async move {
            let mut collected = String::new();
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                collected.push_str(&line);
                collected.push('\n');
            }
            collected
        });
        Ok(Self {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            stderr,
        })
    }

    /// Writes one line to the program's stdin.
    pub async fn send(&mut self, line: &str) -> Result<(), AgentError> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Ok(());
        };
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
    }

    /** Reads stdout until `pick` finds the answer in a line, then stops the
    program. Stdin stays open meanwhile, since some programs stop reading
    their requests once it closes. Fails with the reason, and the end of what
    the program wrote to stderr, when it ends or `limit` passes first. */
    pub async fn answer<T>(
        mut self,
        limit: Duration,
        mut pick: impl FnMut(&str) -> Option<T>,
    ) -> Result<T, String> {
        let deadline = tokio::time::Instant::now() + limit;
        let outcome = loop {
            match tokio::time::timeout_at(deadline, self.lines.next_line()).await {
                Err(_) => break Err(format!("it did not answer within {} s", limit.as_secs())),
                Ok(Err(error)) => break Err(format!("its output could not be read: {error}")),
                Ok(Ok(None)) => break Err("it ended without answering".to_owned()),
                Ok(Ok(Some(line))) => {
                    if let Some(found) = pick(&line) {
                        break Ok(found);
                    }
                }
            }
        };
        drop(self.stdin.take());
        let _ = self.child.kill().await;
        let stderr = match tokio::time::timeout(DRAIN_AFTER_EXIT, self.stderr).await {
            Ok(Ok(text)) => tail(&text),
            _ => String::new(),
        };
        outcome.map_err(|reason| {
            if stderr.is_empty() {
                reason
            } else {
                format!("{reason}; it said: {stderr}")
            }
        })
    }
}

/// The last few non-empty lines of a program's error output.
fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = &lines[lines.len().saturating_sub(4)..];
    if tail.is_empty() {
        "exited with an error and no message".to_owned()
    } else {
        tail.join(" / ")
    }
}

#[cfg(test)]
mod tests {
    use super::last_lines;

    #[test]
    fn error_output_is_trimmed_to_its_end() {
        assert_eq!(last_lines("\n\n"), "exited with an error and no message");
        assert_eq!(last_lines("a\nb\nc\nd\ne\n"), "b / c / d / e");
    }
}
