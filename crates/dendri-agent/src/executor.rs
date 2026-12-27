use std::collections::HashMap;
use std::sync::Arc;
use std::thread;

use async_trait::async_trait;
use dendri_desktop::{Desktop, Reach};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, watch, Mutex};
use tokio_util::sync::CancellationToken;

use crate::drawing::Board;
use crate::files::Handed;
use crate::mark::MarkStage;
use crate::memory::Memory;
use crate::past::Past;
use crate::plans::{PlannedTasks, Reminders};
use crate::provider::RunEvent;
use crate::settings::{ActionRule, ControlSettings};
use dendri_core::i18n;
use dendri_desktop::controls::Controls;

use crate::tool::{self, ToolContext, ToolKind, ToolOutput, ToolSpec};
use crate::AgentError;

/// A tool call waiting for the user's answer.
#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub tool: String,
    /// What it does, in the language Dendri is shown in.
    pub summary: String,
    /// The same in English, which Dendri's voice speaks.
    pub spoken: String,
}

/// Asks the user whether an action may run. The app implements this with its prompt card.
#[async_trait]
pub trait Approval: Send + Sync {
    async fn approve(&self, request: ApprovalRequest) -> bool;
}

/// What tools read and change besides the screen, shared with the app.
#[derive(Clone)]
pub struct Stores {
    pub memory: Memory,
    pub board: Board,
    pub handed: Handed,
    pub reminders: Reminders,
    pub planned: PlannedTasks,
    pub past: Past,
}

struct Job {
    name: &'static str,
    args: Value,
    call: u64,
    control: ControlSettings,
    /// The run this call belongs to; a stop cancels it, which ends a running command.
    run: CancellationToken,
    reply: oneshot::Sender<Result<ToolOutput, AgentError>>,
}

enum Message {
    Run(Job),
    /** Shows where a call will land before it runs, so Dendri's pointer can get
    there first. Answers whether anything was shown. */
    Preview {
        name: &'static str,
        args: Value,
        call: u64,
        shown: oneshot::Sender<bool>,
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
    /// Numbers calls, so the pointer layer can say which one it has reached.
    calls: Arc<std::sync::atomic::AtomicU64>,
    /// What Dendri's pointer has reached, so an action happens as it presses.
    pointer: Arc<watch::Sender<PointerGate>>,
    board: Board,
}

/// Whether actions wait for Dendri's pointer, and the last call it has reached.
#[derive(Debug, Clone, Copy, Default)]
struct PointerGate {
    /// The pointer is drawn; when it is not, actions never wait for it.
    shown: bool,
    /// The newest call the pointer has reached and is pressing on.
    reached: u64,
}

/// Room for tool events a slow listener has not read yet.
const EVENT_BACKLOG: usize = 64;

impl Executor {
    /// Starts the tool thread. Fails when the platform gives no input access.
    pub fn start(
        tools: Vec<ToolSpec>,
        approval: Arc<dyn Approval>,
        control: ControlSettings,
        stores: Stores,
    ) -> Result<Self, AgentError> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let (ready_sender, ready_receiver) = std::sync::mpsc::channel();
        let tool_table: Arc<HashMap<&'static str, ToolSpec>> =
            Arc::new(tools.into_iter().map(|tool| (tool.name, tool)).collect());
        let thread_tools = Arc::clone(&tool_table);
        let initial = control.clone();
        let events = broadcast::channel(EVENT_BACKLOG).0;
        let thread_events = events.clone();
        let board = stores.board.clone();
        thread::Builder::new()
            .name("dendri-tools".into())
            .spawn(move || {
                tool_thread(
                    thread_tools,
                    receiver,
                    initial,
                    stores,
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
            run: Arc::new(std::sync::Mutex::new(stopped_token())),
            talking: Arc::new(watch::channel(false).0),
            heard: Arc::new(std::sync::Mutex::new(Vec::new())),
            calls: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            pointer: Arc::new(watch::channel(PointerGate::default()).0),
            board,
        })
    }

    pub fn tools(&self) -> impl Iterator<Item = &ToolSpec> {
        let mut list: Vec<&ToolSpec> = self.tools.values().collect();
        list.sort_by_key(|tool| tool.name);
        list.into_iter()
    }

    /// What Dendri has drawn on the screen.
    pub fn board(&self) -> &Board {
        &self.board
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

    /** Ends the run that is going, if any. Until the next `begin_run`, every
    tool call is refused, so a program that is not answering one of the user's
    requests, such as one summing up the conversation, cannot touch the desktop. */
    pub fn end_run(&self) {
        if let Ok(mut run) = self.run.lock() {
            *run = stopped_token();
        }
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

    /** Says whether Dendri's pointer is drawn. While it is, each action on the
    screen waits for the pointer to reach its spot, so the click happens as the
    pointer presses. */
    pub fn set_pointer_shown(&self, shown: bool) {
        self.pointer.send_if_modified(|gate| {
            let changed = gate.shown != shown;
            gate.shown = shown;
            changed
        });
    }

    /// The pointer has reached call `call` and is pressing; its action may happen now.
    pub fn pointer_reached(&self, call: u64) {
        self.pointer.send_if_modified(|gate| {
            let newer = call > gate.reached;
            if newer {
                gate.reached = call;
            }
            newer
        });
    }

    /** Waits until the pointer reaches `call`, the pointer is hidden, `limit`
    passes or the run ends. Running out of time is not an error: the action goes
    ahead, so a pointer that cannot draw never holds Dendri up for long. */
    async fn wait_for_pointer(
        &self,
        call: u64,
        limit: std::time::Duration,
        run: &CancellationToken,
    ) -> Result<(), AgentError> {
        let mut gate = self.pointer.subscribe();
        let reached = gate.wait_for(|gate| !gate.shown || gate.reached >= call);
        tokio::select! {
            outcome = tokio::time::timeout(limit, reached) => {
                if outcome.is_err() {
                    tracing::debug!(call, "the pointer did not arrive in time; acting anyway");
                }
                Ok(())
            }
            () = run.cancelled() => Err(AgentError::Cancelled),
        }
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
        let _ = self.events.send(RunEvent::ToolStarted {
            tool: name.to_owned(),
            summary,
            intent,
        });
        let mut result = self.call_quietly(name, args).await;
        if let Ok(output) = &mut result {
            self.flag_planted_orders(output).await;
        }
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

    /// Warns the model, and tells the user, when a result reads like orders aimed at an AI.
    async fn flag_planted_orders(&self, output: &mut ToolOutput) {
        if !self.control().await.warn_on_planted_orders {
            return;
        }
        let Some(phrase) = crate::injection::suspicious(&output.text) else {
            return;
        };
        tracing::warn!(
            phrase,
            "text read off the computer looked like orders to an AI"
        );
        output.text = format!("{} {}", output.text, crate::injection::warning(phrase));
        let _ = self.events.send(RunEvent::Note(format!(
            "Text on screen said \"{phrase}\". Dendri was told to ignore it and keep to your request."
        )));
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
        let rule = control.rule_for(tool.name);
        if rule == ActionRule::Block {
            return Err(AgentError::Blocked(tool.name.to_owned()));
        }
        let call = self
            .calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        // Dendri's pointer sets off for the spot while the user decides, or straight away.
        let shown = if tool.mark.is_some() && self.pointer.borrow().shown {
            let (shown, was_shown) = oneshot::channel();
            let _ = self.sender.send(Message::Preview {
                name: tool.name,
                args: args.clone(),
                call,
                shown,
            });
            was_shown.await.unwrap_or(false)
        } else {
            false
        };
        if tool.kind.needs_yes(&control) || rule == ActionRule::Ask {
            let summary = (tool.summarize)(&args);
            let request = ApprovalRequest {
                tool: tool.name.to_owned(),
                summary: summary.clone(),
                spoken: i18n::in_language(i18n::ENGLISH, || (tool.summarize)(&args)),
            };
            let approved = tokio::select! {
                approved = self.approval.approve(request) => approved,
                () = run.cancelled() => return Err(AgentError::Cancelled),
            };
            if !approved {
                return Err(AgentError::Declined(summary));
            }
        }
        if shown && tool.kind == ToolKind::Act {
            let limit = std::time::Duration::from_millis(u64::from(control.pointer_wait_ms));
            self.wait_for_pointer(call, limit, &run).await?;
        }
        let (reply, answer) = oneshot::channel();
        let job = Job {
            name: tool.name,
            args,
            call,
            control,
            run: run.clone(),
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
    stores: Stores,
    ready: std::sync::mpsc::Sender<Result<(), AgentError>>,
    events: broadcast::Sender<RunEvent>,
) {
    let reach = Reach::new(control.automation_timeout_ms);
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
        reach,
        last_screenshot: None,
        controls: Controls::default(),
        hand_at: None,
        notices: Vec::new(),
        glimpse: None,
        memory: stores.memory,
        board: stores.board,
        handed: stores.handed,
        reminders: stores.reminders,
        planned: stores.planned,
        past: stores.past,
        run: stopped_token(),
    };
    while let Some(message) = receiver.blocking_recv() {
        match message {
            Message::Reset => {
                context.last_screenshot = None;
                context.controls = Controls::default();
                context.hand_at = None;
            }
            Message::Preview {
                name,
                args,
                call,
                shown,
            } => {
                let marked = send_mark(
                    &tools,
                    &context,
                    name,
                    &args,
                    MarkStage::Planned,
                    call,
                    &events,
                );
                let _ = shown.send(marked);
            }
            Message::Run(job) => {
                if job.control.automation_timeout_ms != context.control.automation_timeout_ms {
                    context.reach = Reach::new(job.control.automation_timeout_ms);
                }
                context.control = job.control.clone();
                context.run = job.run.clone();
                let result = run_job(&tools, &mut context, &job, &events);
                for notice in context.notices.drain(..) {
                    let _ = events.send(RunEvent::Note(notice));
                }
                if let Some(glimpse) = context.glimpse.take() {
                    let _ = events.send(RunEvent::Looked(glimpse));
                }
                let _ = job.reply.send(result);
            }
        }
    }
}

/** Tells the app where a call lands, and answers whether it did. A call whose
arguments do not map to the screen shows nothing here; running it reports the
problem to the model. */
fn send_mark(
    tools: &HashMap<&'static str, ToolSpec>,
    context: &ToolContext,
    name: &str,
    args: &Value,
    stage: MarkStage,
    call: u64,
    events: &broadcast::Sender<RunEvent>,
) -> bool {
    let Some(locate) = tools.get(name).and_then(|tool| tool.mark) else {
        return false;
    };
    match locate(context, args) {
        Ok(mark) => events.send(RunEvent::Mark { mark, stage, call }).is_ok(),
        Err(error) => {
            tracing::debug!(%error, "no mark for this call");
            false
        }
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
    send_mark(
        tools,
        context,
        job.name,
        &job.args,
        MarkStage::Doing,
        job.call,
        events,
    );
    let args = &job.args;
    let output = (tool.run)(context, args)?;
    if tool.kind != ToolKind::Act || output.settled || !context.control.look_after_action {
        return Ok(output);
    }
    check_result(context, output)
}

/** Looks again after an action so the model sees what it changed, or hears
that nothing did, the way a person glances at the screen after clicking. A
failed look keeps the action's result. */
fn check_result(context: &mut ToolContext, output: ToolOutput) -> Result<ToolOutput, AgentError> {
    match context.look_after_action() {
        Ok(look) => Ok(ToolOutput {
            text: format!("{} The screen now: {}", output.text, look.text),
            image: look.image,
            settled: false,
        }),
        Err(error) => {
            tracing::debug!(%error, "could not look after the action");
            Ok(output)
        }
    }
}

/// A token that is already cancelled, which is what "no run is going" looks like.
fn stopped_token() -> CancellationToken {
    let token = CancellationToken::new();
    token.cancel();
    token
}
