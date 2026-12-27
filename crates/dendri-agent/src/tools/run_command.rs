// Runs one terminal command until it ends or the user stops Dendri, and hands its output back.
use dendri_core::tr;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use dendri_desktop::ProcessTree;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::tool::{string, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

const NAME: &str = "run_command";
/// How often a running command is checked for having finished.
const POLL: Duration = Duration::from_millis(50);
/** How long output may keep arriving after the command ends. A program it
started can inherit its output pipe and hold it open for as long as it runs. */
const OUTPUT_GRACE: Duration = Duration::from_secs(1);
/// Bytes read from a pipe at a time.
const CHUNK: usize = 8 * 1024;
/// Longest command shown in a permission prompt before it is shortened.
const SUMMARY_CHARS: usize = 160;

/// The shell a command runs in, and the arguments that hand it the command line.
#[cfg(windows)]
const SHELL: (&str, &[&str]) = (
    "powershell.exe",
    &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"],
);
#[cfg(not(windows))]
const SHELL: (&str, &[&str]) = ("sh", &["-c"]);

pub fn register() -> ToolSpec {
    ToolSpec {
        name: NAME,
        description: "Run a terminal command (PowerShell on Windows) and get its output. Use it when a command is clearly faster or more reliable than clicking, such as reading a file or listing a folder. To open an app, use open_app instead. The user may be asked to allow each command first.",
        kind: ToolKind::Command,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "The full command line." },
                    "directory": { "type": "string", "description": "Folder to run it in. Defaults to the user's home folder." }
                },
                "required": ["command"]
            })
        },
        summarize: |args| {
            let command = args.get("command").and_then(Value::as_str).unwrap_or("");
            tr!("Run `{}`", shorten(command.trim(), SUMMARY_CHARS))
        },
        mark: None,
        run,
    }
}

fn run(context: &mut ToolContext, args: &Value) -> Result<ToolOutput, AgentError> {
    let command = string(NAME, args, "command")?.trim();
    if command.is_empty() {
        return Err(bad("`command` is empty"));
    }
    let directory = match args.get("directory").and_then(Value::as_str) {
        Some(folder) if !folder.trim().is_empty() => PathBuf::from(folder.trim()),
        _ => home().ok_or_else(|| bad("no home folder to run in; give `directory`"))?,
    };
    if !directory.is_dir() {
        return Err(bad(&format!("{} is not a folder", directory.display())));
    }
    let limit = context.control.command_output_chars as usize;
    let finished = execute(command, &directory, &context.run)?;
    Ok(ToolOutput::text(report(&finished, limit)))
}

struct Finished {
    /// `None` when the user stopped Dendri while the command ran.
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn execute(
    command: &str,
    directory: &PathBuf,
    stop: &CancellationToken,
) -> Result<Finished, AgentError> {
    let (program, shell_args) = SHELL;
    let mut process = Command::new(program);
    process
        .args(shell_args)
        .arg(command)
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: no console flashes up over the user's apps.
        process.creation_flags(0x0800_0000);
    }
    let mut tree = ProcessTree::spawn(&mut process)?;
    // Both pipes are drained on their own threads so a chatty command never blocks on a full pipe.
    let stdout = drain(tree.child().stdout.take());
    let stderr = drain(tree.child().stderr.take());
    let code = wait(&mut tree, stop)?;
    let until = Instant::now() + OUTPUT_GRACE;
    Ok(Finished {
        code,
        stdout: collect(stdout, until),
        stderr: collect(stderr, until),
    })
}

/** Waits for the command however long it takes, stopping it and everything it
started when `stop` is cancelled. Returns its exit code, or `None` when it was stopped. */
fn wait(tree: &mut ProcessTree, stop: &CancellationToken) -> Result<Option<i32>, AgentError> {
    loop {
        if let Some(status) = tree.child().try_wait()? {
            return Ok(Some(status.code().unwrap_or(-1)));
        }
        if stop.is_cancelled() {
            tree.stop()?;
            return Ok(None);
        }
        thread::sleep(POLL);
    }
}

/// Reads a pipe on its own thread, passing on each piece as it arrives.
fn drain(pipe: Option<impl Read + Send + 'static>) -> Option<Receiver<Vec<u8>>> {
    let mut pipe = pipe?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = vec![0; CHUNK];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if sender.send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "a command's output ended early");
                    break;
                }
            }
        }
    });
    Some(receiver)
}

/// Gathers what a pipe produced, until it closes or `until` passes.
fn collect(pieces: Option<Receiver<Vec<u8>>>, until: Instant) -> String {
    let mut bytes = Vec::new();
    if let Some(pieces) = pieces {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match pieces.recv_timeout(left) {
                Ok(piece) => bytes.extend_from_slice(&piece),
                Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout) => break,
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What the model reads: the exit code, then each stream, each cut to `limit` characters.
fn report(finished: &Finished, limit: usize) -> String {
    let mut text = match finished.code {
        Some(code) => format!("The command exited with code {code}."),
        None => {
            "The user stopped Dendri, so the command was stopped before it finished.".to_owned()
        }
    };
    for (label, stream) in [("Output", &finished.stdout), ("Errors", &finished.stderr)] {
        let stream = stream.trim_end();
        if !stream.is_empty() {
            text.push_str(&format!("\n{label}:\n{}", shorten(stream, limit)));
        }
    }
    text
}

/// Cuts `text` to `limit` characters, saying how much was left out.
fn shorten(text: &str, limit: usize) -> String {
    let total = text.chars().count();
    if total <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}... ({} more characters)", total - limit)
}

fn home() -> Option<PathBuf> {
    dendri_core::home_dir()
}

fn bad(detail: &str) -> AgentError {
    AgentError::BadArguments {
        tool: NAME.to_owned(),
        detail: detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_output_is_cut_and_counted() {
        assert_eq!(shorten("abc", 3), "abc");
        assert_eq!(shorten("abcdef", 3), "abc... (3 more characters)");
        assert_eq!(shorten("", 0), "");
    }

    #[test]
    fn report_names_the_exit_and_each_stream() {
        let finished = Finished {
            code: Some(2),
            stdout: "listed\n".into(),
            stderr: String::new(),
        };
        assert_eq!(
            report(&finished, 100),
            "The command exited with code 2.\nOutput:\nlisted"
        );
        let stopped = Finished {
            code: None,
            ..finished
        };
        assert!(report(&stopped, 100).starts_with("The user stopped Dendri"));
    }

    #[test]
    fn a_command_runs_and_its_output_comes_back() {
        let directory = std::env::temp_dir();
        let finished = execute("echo dendri", &directory, &CancellationToken::new()).unwrap();
        assert_eq!(finished.code, Some(0));
        assert_eq!(finished.stdout.trim(), "dendri");
    }

    #[test]
    fn a_program_left_running_does_not_hold_the_result() {
        let directory = std::env::temp_dir();
        #[cfg(windows)]
        let lingering = "Start-Process -NoNewWindow powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep 20'; 'started'";
        #[cfg(not(windows))]
        let lingering = "sleep 20 & echo started";
        let started = Instant::now();
        let finished = execute(lingering, &directory, &CancellationToken::new()).unwrap();
        assert_eq!(finished.code, Some(0));
        assert_eq!(finished.stdout.trim(), "started");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_command_runs_until_the_user_stops_dendri() {
        let directory = std::env::temp_dir();
        #[cfg(windows)]
        let slow = "Start-Sleep -Seconds 30";
        #[cfg(not(windows))]
        let slow = "sleep 30";
        let stop = CancellationToken::new();
        let stopper = stop.clone();
        let started = Instant::now();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            stopper.cancel();
        });
        let finished = execute(slow, &directory, &stop).unwrap();
        assert_eq!(finished.code, None);
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
