use std::collections::HashMap;
use std::sync::Arc;
use std::thread;

use async_trait::async_trait;
use dendri_desktop::Desktop;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, watch, Mutex};
use tokio_util::sync::CancellationToken;

use crate::mark::MarkStage;
use crate::memory::Memory;
use crate::provider::RunEvent;
use crate::settings::{ControlMode, ControlSettings};
use crate::tool::{self, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

/// A tool call waiting for the user's answer.
#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub tool: String,
    pub summary: String,
}

/// Asks the user whether an action may run. The app implements this with its prompt card.
#[async_trait]
pub trait Approval: Send + Sync {
    async fn approve(&self, request: ApprovalRequest) -> bool;
}

struct Job {
    name: &'static str,
    args: Value,
    control: ControlSettings,
    check_takeover: bool,
    reply: oneshot::Sender<Result<ToolOutput, AgentError>>,
}

enum Message {
    Run(Job),
    /// Shows where a call would land while the user decides whether to allow it.
    Preview {
        name: &'static str,
        args: Value,
    },
    Reset,
}

/**
    Runs tool calls one at a time on a dedicated thread that owns the desktop handle,
    after checking control mode and asking for approval when needed.
*/
#[derive(Clone)]
pub struct Executor {
    tools: Arc<HashMap<&'static str, ToolSpec>>,
    sender: mpsc::UnboundedSender<Message>,
    approval: Arc<dyn Approval>,
    control: Arc<Mutex<ControlSettings>>,
    /// Keeps calls from the bridge and the built-in loop one at a time, approval included.
    serial: Arc<Mutex<()>>,
    /// Tool progress for whoever shows the current run.
    events: broadcast::Sender<RunEvent>,
    /// The run tool calls belong to; cancelling it refuses further calls.
    run: Arc<std::sync::Mutex<CancellationToken>>,
    /// The user is still speaking, so actions wait for the rest of the request.
    talking: Arc<watch::Sender<bool>>,
    /// Words the user said after the run started, not yet passed to the model.
    heard: Arc<std::sync::Mutex<Vec<String>>>,
}

/// Room for tool events a slow listener has not read yet.
const EVENT_BACKLOG: usize = 64;

impl Executor {
    /// Starts the tool thread. Fails when the platform gives no input access.
    pub fn start(
        tools: Vec<ToolSpec>,
        approval: Arc<dyn Approval>,
        control: ControlSettings,
        memory: Memory,
    ) -> Result<Self, AgentError> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let (ready_sender, ready_receiver) = std::sync::mpsc::channel();
        let tool_table: Arc<HashMap<&'static str, ToolSpec>> =
            Arc::new(tools.into_iter().map(|tool| (tool.name, tool)).collect());
        let thread_tools = Arc::clone(&tool_table);
        let initial = control.clone();
        let events = broadcast::channel(EVENT_BACKLOG).0;
        let thread_events = events.clone();
        thread::Builder::new()
            .name("dendri-tools".into())
            .spawn(move || {
                tool_thread(
                    thread_tools,
                    receiver,
                    initial,
                    memory,
                    ready_sender,
                    thread_events,
                )
            })?;
        ready_receiver
            .recv()
            .map_err(|_| AgentError::Protocol("the tool thread stopped while starting".into()))??;
        Ok(Self {
            tools: tool_table,
            sender,
            approval,
            control: Arc::new(Mutex::new(control)),
            serial: Arc::new(Mutex::new(())),
            events,
            run: Arc::new(std::sync::Mutex::new(CancellationToken::new())),
            talking: Arc::new(watch::channel(false).0),
            heard: Arc::new(std::sync::Mutex::new(Vec::new())),
        })
    }

    pub fn tools(&self) -> impl Iterator<Item = &ToolSpec> {
        let mut list: Vec<&ToolSpec> = self.tools.values().collect();
        list.sort_by_key(|tool| tool.name);
        list.into_iter()
    }

    pub async fn set_control(&self, control: ControlSettings) {
        *self.control.lock().await = control;
    }

    pub async fn control(&self) -> ControlSettings {
        self.control.lock().await.clone()
    }

    /**
        Starts a new run: forgets the last screenshot and pointer position and ties
        later calls to `cancel`, which is also triggered when the user takes over.
    */
    pub fn begin_run(&self, cancel: CancellationToken) {
        let _ = self.sender.send(Message::Reset);
        if let Ok(mut run) = self.run.lock() {
            *run = cancel;
        }
        self.take_heard();
    }

    /** Says whether the user is still speaking. While they are, the model may
    look and point but every action waits until they stop. */
    pub fn set_talking(&self, talking: bool) {
        self.talking.send_if_modified(|now| {
            let changed = *now != talking;
            *now = talking;
            changed
        });
    }

    /// Words the user added during the run, handed to the model with its next tool result.
    pub fn hear_more(&self, words: &str) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        if let Ok(mut heard) = self.heard.lock() {
            heard.push(words.to_owned());
        }
    }

    /// Takes the words the model has not been given yet, joined into one line.
    pub fn take_heard(&self) -> Option<String> {
        let mut heard = self.heard.lock().ok()?;
        if heard.is_empty() {
            return None;
        }
        Some(std::mem::take(&mut *heard).join(" "))
    }

    /// Holds an action until the user stops speaking, or the run ends.
    async fn wait_until_quiet(&self, run: &CancellationToken) -> Result<(), AgentError> {
        let mut talking = self.talking.subscribe();
        tokio::select! {
            quiet = talking.wait_for(|talking| !*talking) => quiet
                .map(|_| ())
                .map_err(|_| AgentError::Protocol("the talking signal closed".into())),
            () = run.cancelled() => Err(AgentError::Cancelled),
        }
    }

    /// Tool progress events from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<RunEvent> {
        self.events.subscribe()
    }

    fn current_run(&self) -> CancellationToken {
        self.run.lock().map(|run| run.clone()).unwrap_or_default()
    }

    /// One line describing a call, for the activity list.
    pub fn summarize(&self, name: &str, args: &Value) -> String {
        self.tools
            .get(name)
            .map_or_else(|| name.to_owned(), |tool| (tool.summarize)(args))
    }

    /**
        Runs one tool call, asking first when the control mode says so, and
        reports it to subscribers.
    */
    pub async fn call(&self, name: &str, args: Value) -> Result<ToolOutput, AgentError> {
        let summary = self.summarize(name, &args);
        let intent = tool::intent(&args);
        let _ = self.events.send(RunEvent::ToolStarted { summary, intent });
        let mut result = self.call_quietly(name, args).await;
        if let (Ok(output), Some(words)) = (&mut result, self.take_heard()) {
            output.text = format!("{} {}", output.text, heard_note(&words));
        }
        let detail = match &result {
            Ok(output) => output.text.clone(),
            Err(error) => error.to_string(),
        };
        let _ = self.events.send(RunEvent::ToolFinished {
            ok: result.is_ok(),
            detail,
        });
        if matches!(result, Err(AgentError::UserTookOver)) {
            self.current_run().cancel();
        }
        result
    }

    async fn call_quietly(&self, name: &str, args: Value) -> Result<ToolOutput, AgentError> {
        let tool = self
            .tools
            .get(name)
            .ok_or_else(|| AgentError::UnknownTool(name.to_owned()))?;
        let run = self.current_run();
        if run.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let acting = tool.kind == ToolKind::Act;
        if tool.kind.changes_things() {
            self.wait_until_quiet(&run).await?;
            /* Words that came after the model chose this action may change it, so
            the model hears them before anything is done. */
            if let Some(words) = self.take_heard() {
                return Err(AgentError::HeardMore(words));
            }
        }
        let _turn = self.serial.lock().await;
        let control = self.control().await;
        if tool.kind.needs_yes(&control) {
            let summary = (tool.summarize)(&args);
            let request = ApprovalRequest {
                tool: tool.name.to_owned(),
                summary: summary.clone(),
            };
            let _ = self.sender.send(Message::Preview {
                name: tool.name,
                args: args.clone(),
            });
            let approved = tokio::select! {
                approved = self.approval.approve(request) => approved,
                () = run.cancelled() => return Err(AgentError::Cancelled),
            };
            if !approved {
                return Err(AgentError::Declined(summary));
            }
        }
        let (reply, answer) = oneshot::channel();
        let check_takeover = acting && control.mode == ControlMode::Autonomous;
        let job = Job {
            name: tool.name,
            args,
            control,
            check_takeover,
            reply,
        };
        self.sender
            .send(Message::Run(job))
            .map_err(|_| AgentError::Protocol("the tool thread stopped".into()))?;
        answer
            .await
            .map_err(|_| AgentError::Protocol("the tool thread dropped a call".into()))?
    }
}

/// How words the user added mid-run reach the model, after a tool's own result.
fn heard_note(words: &str) -> String {
    format!("Meanwhile the user added: \"{words}\". Fold it into the task.")
}

fn tool_thread(
    tools: Arc<HashMap<&'static str, ToolSpec>>,
    mut receiver: mpsc::UnboundedReceiver<Message>,
    control: ControlSettings,
    memory: Memory,
    ready: std::sync::mpsc::Sender<Result<(), AgentError>>,
    events: broadcast::Sender<RunEvent>,
) {
    let desktop = match Desktop::new() {
        Ok(desktop) => desktop,
        Err(error) => {
            let _ = ready.send(Err(error.into()));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    let mut context = ToolContext {
        desktop,
        control,
        last_screenshot: None,
        pointer_left_at: None,
        glimpse: None,
        memory,
    };
    while let Some(message) = receiver.blocking_recv() {
        match message {
            Message::Reset => {
                context.last_screenshot = None;
                context.pointer_left_at = None;
            }
            Message::Preview { name, args } => {
                send_mark(&tools, &context, name, &args, MarkStage::Planned, &events);
            }
            Message::Run(job) => {
                context.control = job.control.clone();
                let result = run_job(&tools, &mut context, &job, &events);
                if let Some(glimpse) = context.glimpse.take() {
                    let _ = events.send(RunEvent::Looked(glimpse));
                }
                let _ = job.reply.send(result);
            }
        }
    }
}

/** Tells the app where a call lands. A call whose arguments do not map to the
screen shows nothing here; running it reports the problem to the model. */
fn send_mark(
    tools: &HashMap<&'static str, ToolSpec>,
    context: &ToolContext,
    name: &str,
    args: &Value,
    stage: MarkStage,
    events: &broadcast::Sender<RunEvent>,
) {
    let Some(locate) = tools.get(name).and_then(|tool| tool.mark) else {
        return;
    };
    match locate(context, args) {
        Ok(mark) => {
            let _ = events.send(RunEvent::Mark { mark, stage });
        }
        Err(error) => tracing::debug!(%error, "no mark for this call"),
    }
}

fn run_job(
    tools: &HashMap<&'static str, ToolSpec>,
    context: &mut ToolContext,
    job: &Job,
    events: &broadcast::Sender<RunEvent>,
) -> Result<ToolOutput, AgentError> {
    let tool = tools
        .get(job.name)
        .ok_or_else(|| AgentError::UnknownTool(job.name.to_owned()))?;
    if job.check_takeover && user_took_over(context)? {
        context.pointer_left_at = None;
        return Err(AgentError::UserTookOver);
    }
    send_mark(
        tools,
        context,
        job.name,
        &job.args,
        MarkStage::Doing,
        events,
    );
    let args = &job.args;
    let output = (tool.run)(context, args)?;
    if tool.kind != ToolKind::Act {
        return Ok(output);
    }
    context.pointer_left_at = Some(context.desktop.pointer()?);
    if !context.control.look_after_action {
        return Ok(output);
    }
    check_result(context, output)
}

/** Looks again after an action so the model sees what it changed, the way a
person glances at the screen after clicking. A failed look keeps the action's result. */
fn check_result(context: &mut ToolContext, output: ToolOutput) -> Result<ToolOutput, AgentError> {
    thread::sleep(std::time::Duration::from_millis(u64::from(
        context.control.settle_ms,
    )));
    match context.look(None) {
        Ok(look) => Ok(ToolOutput {
            text: format!("{} The screen now: {}", output.text, look.text),
            image: look.image,
        }),
        Err(error) => {
            tracing::debug!(%error, "could not look after the action");
            Ok(output)
        }
    }
}

fn user_took_over(context: &ToolContext) -> Result<bool, AgentError> {
    let limit = context.control.take_back_distance;
    let Some(left_at) = context.pointer_left_at else {
        return Ok(false);
    };
    if limit == 0 {
        return Ok(false);
    }
    let now = context.desktop.pointer()?;
    Ok(moved_beyond(left_at, now, limit))
}

fn moved_beyond(from: (i32, i32), to: (i32, i32), limit: u32) -> bool {
    let dx = f64::from(to.0 - from.0);
    let dy = f64::from(to.1 - from.1);
    (dx * dx + dy * dy).sqrt() > f64::from(limit)
}

#[cfg(test)]
mod tests {
    use super::moved_beyond;

    #[test]
    fn small_jitter_is_not_a_takeover() {
        assert!(!moved_beyond((100, 100), (110, 105), 24));
        assert!(moved_beyond((100, 100), (140, 100), 24));
    }
}
