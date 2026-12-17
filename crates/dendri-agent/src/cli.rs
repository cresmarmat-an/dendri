/*!
    Shared plumbing for CLI providers: finding the program, starting it without a
    console window, feeding stdin and reading stdout line by line, and stopping it
    when the user cancels.
*/

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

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
    mut command: Command,
    program: &Path,
    stdin: Option<&str>,
) -> Result<String, AgentError> {
    let mut child = command
        .spawn()
        .map_err(|error| failure(program, error.to_string()))?;
    write_stdin(&mut child, stdin).await?;
    let result = tokio::time::timeout(LIST_TIMEOUT, child.wait_with_output())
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

/**
    Starts a command, writes `stdin`, and hands each stdout line to `on_line`
    until it exits. Returns the last stderr lines when it fails.
*/
pub async fn stream_lines(
    mut command: Command,
    program: &Path,
    stdin: &str,
    cancel: &CancellationToken,
    mut on_line: impl FnMut(&str),
) -> Result<(), AgentError> {
    let mut child = command
        .spawn()
        .map_err(|error| failure(program, error.to_string()))?;
    write_stdin(&mut child, Some(stdin)).await?;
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
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                let _ = child.kill().await;
                return Err(AgentError::Cancelled);
            }
            line = lines.next_line() => match line? {
                Some(line) => on_line(&line),
                None => break,
            },
        }
    }
    let status = child.wait().await?;
    let stderr = stderr_task.await.unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        Err(failure(program, last_lines(&stderr)))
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
