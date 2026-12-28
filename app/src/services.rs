/*!
    Background machinery the windows talk to: the async runtime, the tool
    executor, the MCP bridge for CLI agents, and the model providers. The UI
    never blocks on any of it; results come back as `UiEvent`s.
*/

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use dendri_agent::archive::Archive;
use dendri_agent::bridge::{write_mcp_config, BridgeCommand, BridgeServer, SERVER_NAME};
use dendri_agent::drawing::Board;
use dendri_agent::files::Handed;
use dendri_agent::past::Past;
use dendri_agent::plans::{PlannedTasks, Reminders};
use dendri_agent::quick::{self, Quick};
use dendri_agent::{
    build_providers, AgentSettings, ControlMode, ControlSettings, Executor, Memory, Provider,
    ProviderContext, ProviderStatus, RunEvent, RunRequest, Stores,
};
use dendri_core::AppPaths;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

use crate::events::{ListingStep, Notifier, RunProblem, UiApproval, UiEvent};
use crate::hearing_download::HearingDownload;

/// Worker threads for provider calls and the bridge. Most of the time they sleep on I/O.
const WORKER_THREADS: usize = 2;
/** How many times a program is asked for its models. A first start after
sign-in or on a cold disk can miss the wait; the next one is warm. */
const LIST_ATTEMPTS: u32 = 2;
/// How long a finished run waits for its last events to reach the UI.
const EVENT_DRAIN: Duration = Duration::from_secs(2);

/// A prompt ready to send.
pub struct RunSpec {
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub mode: ControlMode,
    /// What Dendri can do itself without the model, if the request is that plain.
    pub quick: Option<Quick>,
}

pub struct Services {
    runtime: Runtime,
    executor: Executor,
    _bridge: Option<BridgeServer>,
    context: ProviderContext,
    providers: Vec<Arc<dyn Provider>>,
    notifier: Notifier,
    generation: u64,
    /** Lets one model program start at a time. Several Node or Rust programs
    starting together on a slow PC, while Dendri loads its own models, each took
    longer than the wait for an answer, so the first look often came back empty. */
    program_starts: Arc<tokio::sync::Semaphore>,
    /// Notes about the user, shared with the `remember` tool and the Memory page.
    pub memory: Memory,
    /// Files handed over with the request, the only ones tools open.
    pub handed: Handed,
    pub reminders: Reminders,
    /// Tasks the model put on a schedule, for the app to keep.
    pub planned: PlannedTasks,
    /// Earlier tasks, which the user may keep Dendri from looking at.
    pub past: Past,
    /// Why CLI agents cannot reach Dendri's tools, if the bridge failed to start.
    pub bridge_error: Option<String>,
}

impl Services {
    pub fn start(
        paths: AppPaths,
        archive: &Archive,
        look_up: bool,
        agent: AgentSettings,
        control: ControlSettings,
        notifier: Notifier,
    ) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("dendri-worker")
            .enable_all()
            .build()
            .context("could not start the async runtime")?;
        let approval = Arc::new(UiApproval::new(notifier.clone()));
        let memory = Memory::new(archive.clone());
        let handed = Handed::default();
        let reminders = Reminders::open(&paths.reminders_file());
        let planned = PlannedTasks::default();
        let past = Past::new(archive, look_up);
        let executor = Executor::start(
            dendri_agent::tools(),
            approval,
            control,
            Stores {
                memory: memory.clone(),
                // Only Windows has a layer that clicks pass through without blanking it.
                board: Board::new(cfg!(windows)),
                handed: handed.clone(),
                reminders: reminders.clone(),
                planned: planned.clone(),
                past: past.clone(),
            },
        )
        .context("could not get keyboard and mouse access")?;
        let (bridge, bridge_error) = match runtime
            .block_on(BridgeServer::start(executor.clone(), &paths.bridge_file()))
        {
            Ok(bridge) => (Some(bridge), None),
            Err(error) => {
                tracing::error!(%error, "the MCP bridge did not start; CLI agents will have no computer tools");
                (None, Some(error.to_string()))
            }
        };
        let http = reqwest::Client::builder()
            .user_agent(concat!("Dendri/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("could not set up HTTPS")?;
        let installed_bridge = bridge_program()?;
        let (bridge_command, bridge_error) = if installed_bridge.exists() {
            let command = bridge_command(&paths, installed_bridge);
            (command, bridge_error)
        } else {
            let missing = format!(
                "{} is missing, so CLI models cannot use the computer. Keep it in the same folder as Dendri.",
                installed_bridge.display()
            );
            let command = BridgeCommand::new(installed_bridge, &paths.bridge_file());
            (command, bridge_error.or(Some(missing)))
        };
        let context = ProviderContext {
            settings: agent,
            paths,
            bridge: bridge_command,
            executor: executor.clone(),
            formats: Arc::new(dendri_agent::api_formats()),
            http,
        };
        let providers = build_providers(&context);
        Ok(Self {
            runtime,
            executor,
            _bridge: bridge,
            context,
            providers,
            notifier,
            generation: 0,
            program_starts: Arc::new(tokio::sync::Semaphore::new(1)),
            memory,
            handed,
            reminders,
            planned,
            past,
            bridge_error,
        })
    }

    pub fn providers(&self) -> &[Arc<dyn Provider>] {
        &self.providers
    }

    /// What Dendri has drawn on the screen.
    pub fn board(&self) -> &Board {
        self.executor.board()
    }

    /// Generation of the latest refresh; results from older ones are ignored.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Rebuilds providers after their settings changed, such as a new API key profile.
    pub fn rebuild(&mut self, agent: AgentSettings) {
        self.context.settings = agent;
        self.providers = build_providers(&self.context);
    }

    /// Asks every provider for its status and live model list.
    pub fn refresh(&mut self) {
        self.generation += 1;
        for provider in &self.providers {
            self.load(Arc::clone(provider));
        }
    }

    fn load(&self, provider: Arc<dyn Provider>) {
        let notifier = self.notifier.clone();
        let generation = self.generation;
        let starts = Arc::clone(&self.program_starts);
        self.runtime.spawn(async move {
            let id = provider.id();
            let progress = |step| {
                notifier.send(UiEvent::Listing {
                    generation,
                    provider: id.clone(),
                    step,
                })
            };
            // HTTP providers answer in parallel; programs take turns starting.
            let _turn = if provider.help().is_program {
                progress(ListingStep::Queued);
                starts.acquire_owned().await.ok()
            } else {
                None
            };
            progress(ListingStep::Asking { attempt: 1 });
            let status = provider.status().await;
            let missing = matches!(status, ProviderStatus::Missing { .. });
            notifier.send(UiEvent::Status {
                generation,
                provider: id.clone(),
                status,
            });
            if missing {
                return;
            }
            let mut result = provider.models().await;
            for attempt in 2..=LIST_ATTEMPTS {
                let Err(error) = &result else { break };
                if !provider.help().is_program {
                    break;
                }
                tracing::warn!(provider = %id, attempt, %error, "asking for models again");
                progress(ListingStep::Asking { attempt });
                result = provider.models().await;
            }
            let result = result.map_err(|error| error.to_string());
            if let Err(error) = &result {
                tracing::warn!(provider = %id, %error, "could not list models");
            }
            notifier.send(UiEvent::Models {
                generation,
                provider: id,
                result,
            });
        });
    }

    /// Asks a provider's program for its usage limits now; the answer comes back as `UiEvent::Usage`.
    pub fn check_usage(&self, provider: &str) {
        let Some(provider) = self.find(provider) else {
            return;
        };
        let notifier = self.notifier.clone();
        self.runtime.spawn(async move {
            let result = provider.usage().await.map_err(|error| error.to_string());
            if let Err(error) = &result {
                tracing::warn!(provider = %provider.id(), %error, "could not check usage limits");
            }
            notifier.send(UiEvent::Usage {
                provider: provider.id(),
                result,
            });
        });
    }

    fn find(&self, provider: &str) -> Option<Arc<dyn Provider>> {
        self.providers
            .iter()
            .find(|candidate| candidate.id() == provider)
            .cloned()
    }

    pub fn set_control(&self, control: ControlSettings) {
        let executor = self.executor.clone();
        self.runtime
            .spawn(async move { executor.set_control(control).await });
    }

    /// Whether actions wait for Dendri's pointer to reach their spot and press.
    pub fn set_pointer_shown(&self, shown: bool) {
        self.executor.set_pointer_shown(shown);
    }

    /// Dendri's pointer reached call `call` and is pressing, so its action may happen.
    pub fn pointer_reached(&self, call: u64) {
        self.executor.pointer_reached(call);
    }

    /// Tells tool calls whether the user is still speaking, so actions wait for the rest.
    pub fn set_talking(&self, talking: bool) {
        self.executor.set_talking(talking);
    }

    /** Tries a key profile with `key` in the background; what it found comes
    back as `UiEvent::ProviderTested`. Nothing is saved. */
    pub fn test_provider(&self, profile: dendri_agent::ByokProfile, key: String) {
        let notifier = self.notifier.clone();
        let http = self.context.http.clone();
        let formats = Arc::clone(&self.context.formats);
        self.runtime.spawn(async move {
            let found = dendri_agent::profiles::test_profile(&http, &formats, &profile, &key)
                .await
                .map(|found| match found.answered_by {
                    Some(model) => format!("It works: {model} answered."),
                    None if found.models == 1 => "It works and lists 1 model.".to_owned(),
                    None => format!("It works and lists {} models.", found.models),
                })
                .map_err(|error| format!("It did not work: {error}"));
            notifier.send(UiEvent::ProviderTested(found));
        });
    }

    /// Downloads the larger recognizer in the background, unless it is under way or done.
    pub fn download_hearing(&self, download: &HearingDownload) {
        let Some(cancel) = download.begin() else {
            return;
        };
        let download = download.clone();
        let http = self.context.http.clone();
        let notifier = self.notifier.clone();
        self.runtime.spawn(async move {
            download.run(http, cancel).await;
            notifier.send(UiEvent::HearingChanged);
        });
    }

    /** Takes the text selected in the app in use, away from the interface's
    thread because it may wait for the shortcut to be let go. */
    pub fn take_selection(&self, shielded: bool) {
        let notifier = self.notifier.clone();
        self.runtime.spawn_blocking(move || {
            let selected = dendri_desktop::selection::selected(shielded);
            notifier.send(UiEvent::Selected(selected));
        });
    }

    /// Passes words said during a run to the model with its next tool result.
    pub fn hear_more(&self, words: &str) {
        self.executor.hear_more(words);
    }

    /// Words said during the last run that the model never got, because it finished first.
    pub fn unheard(&self) -> Option<String> {
        self.executor.take_heard()
    }

    /** Has the provider get ready for a request with `model`, such as by
    starting its program ahead of time, in the background. */
    pub fn warm_up(&self, provider: &str, model: &str) {
        let Some(provider) = self.find(provider) else {
            return;
        };
        let model = model.to_owned();
        self.runtime
            .spawn(async move { provider.warm_up(&model).await });
    }

    /** Asks the model in the background to sum up older conversation, with no
    tools at all. The answer arrives as `UiEvent::Summarized`; nothing waits on it. */
    pub fn summarize(&self, provider: &str, model: &str, job: dendri_agent::SummaryJob) {
        let Some(provider) = self.find(provider) else {
            return;
        };
        let model = model.to_owned();
        let notifier = self.notifier.clone();
        self.runtime.spawn(async move {
            let started = Instant::now();
            let result = provider
                .answer(&model, &job.question)
                .await
                .map_err(|error| error.to_string());
            match &result {
                Ok(_) => tracing::info!(
                    elapsed_ms = started.elapsed().as_millis(),
                    "summed up older conversation"
                ),
                Err(error) => tracing::warn!(
                    %error,
                    elapsed_ms = started.elapsed().as_millis(),
                    "could not sum up older conversation; its trimmed lines go instead"
                ),
            }
            notifier.send(UiEvent::Summarized { job, result });
        });
    }

    /// Starts a run. The returned token stops it.
    pub fn run(&self, spec: RunSpec) -> Result<CancellationToken, String> {
        let provider = self
            .find(&spec.provider)
            .ok_or_else(|| "That model's provider is gone. Pick another model.".to_owned())?;
        let cancel = CancellationToken::new();
        self.executor.begin_run(cancel.clone());
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let forward = self.notifier.clone();
        let started = Instant::now();
        tracing::info!(provider = %spec.provider, model = %spec.model, "run started");
        let forwarding = self.runtime.spawn(async move {
            let mut timing = RunTiming::default();
            while let Some(event) = receiver.recv().await {
                timing.saw(&event, started);
                forward.send(UiEvent::Run(event));
            }
        });
        let memory = self.memory.context_for(&spec.prompt);
        if !memory.is_empty() {
            tracing::info!(
                notes = memory.lines().count(),
                "added remembered notes to the request"
            );
        }
        let request = RunRequest {
            memory,
            prompt: spec.prompt,
            model: spec.model,
            mode: spec.mode,
            events,
            cancel: cancel.clone(),
        };
        let notifier = self.notifier.clone();
        let executor = self.executor.clone();
        let quick = spec.quick;
        self.runtime.spawn(async move {
            let result = match quick_run(&executor, quick.as_ref(), &request).await {
                Some(result) => result,
                None => provider.run(request).await,
            }
            .map_err(RunProblem::from);
            /* The run's last events, such as a warning that explains an empty
            reply, must reach the UI before the run is marked finished. */
            let _ = tokio::time::timeout(EVENT_DRAIN, forwarding).await;
            // Nothing outside a run may use Dendri's tools.
            executor.end_run();
            if let Err(problem) = &result {
                tracing::warn!(error = %problem.english, "run failed");
            }
            tracing::info!(elapsed_ms = started.elapsed().as_millis(), "run ended");
            notifier.send(UiEvent::RunFinished(result));
        });
        Ok(cancel)
    }
}

/** Carries out a request Dendri can do itself, without the model, the way a
provider would: its steps and words reach the UI as run events. Nothing when
the request needs the model after all. */
async fn quick_run(
    executor: &Executor,
    action: Option<&Quick>,
    request: &RunRequest,
) -> Option<Result<String, dendri_agent::AgentError>> {
    let action = action?;
    let started = Instant::now();
    executor.begin_run(request.cancel.clone());
    let forward = dendri_agent::provider::forward_tool_events(executor, request);
    let result = quick::carry_out(executor, action).await;
    forward.abort();
    let result = result?;
    tracing::info!(
        elapsed_ms = started.elapsed().as_millis(),
        ?action,
        "done without the model"
    );
    if let Ok(line) = &result {
        let _ = request.events.send(RunEvent::Text(line.clone()));
    }
    Some(result)
}

/** Logs how long a run took to reach each first: the program saying it is
ready, the first words, and the first action, so a slow answer shows where
the time went. */
#[derive(Default)]
struct RunTiming {
    note: bool,
    text: bool,
    tool: bool,
}

impl RunTiming {
    fn saw(&mut self, event: &RunEvent, started: Instant) {
        let first = match event {
            RunEvent::Note(_) => first_time(&mut self.note, "the program is ready"),
            RunEvent::Text(_) => first_time(&mut self.text, "first words of the reply"),
            RunEvent::ToolStarted { .. } => first_time(&mut self.tool, "first action"),
            _ => None,
        };
        if let Some(what) = first {
            tracing::info!(elapsed_ms = started.elapsed().as_millis(), "{what}");
        }
    }
}

/// `what` the first time `seen` is false, and marks it seen.
fn first_time(seen: &mut bool, what: &'static str) -> Option<&'static str> {
    (!std::mem::replace(seen, true)).then_some(what)
}

/** How CLIs start the bridge, written out once so a CLI, and the Store check,
read it from the MCP config. From a package, such as the Store copy, the
bridge is first copied out of the install folder: CLIs run outside the
package, and that folder is locked to them and moves with every update. */
fn bridge_command(paths: &AppPaths, installed: PathBuf) -> BridgeCommand {
    let program = if dendri_core::in_package() {
        match copy_bridge_out(paths, &installed) {
            Ok(copy) => copy,
            Err(error) => {
                tracing::warn!(%error, "could not copy dendri-bridge out of the package; CLIs get the packaged one");
                installed
            }
        }
    } else {
        installed
    };
    let command = BridgeCommand::new(program, &paths.bridge_file());
    match write_mcp_config(&paths.mcp_config_file(), SERVER_NAME, &command) {
        Ok(()) => tracing::info!(
            program = %command.program.display(),
            config = %paths.mcp_config_file().display(),
            "CLIs reach Dendri's tools through this bridge"
        ),
        Err(error) => tracing::warn!(%error, "could not write the MCP config for CLIs"),
    }
    command
}

/** Copies the packaged bridge to a folder of this version's own under Dendri's
data folder, unless an identical copy is there, and removes copies left by
other versions. Returns the copy's path. */
fn copy_bridge_out(paths: &AppPaths, installed: &Path) -> std::io::Result<PathBuf> {
    let root = paths.bridge_copy_dir();
    let folder = root.join(env!("CARGO_PKG_VERSION"));
    let copy = folder.join(installed.file_name().unwrap_or_default());
    let wanted = std::fs::read(installed)?;
    if std::fs::read(&copy).ok().as_deref() != Some(wanted.as_slice()) {
        std::fs::create_dir_all(&folder)?;
        let partial = copy.with_extension("partial");
        std::fs::write(&partial, &wanted)?;
        std::fs::rename(&partial, &copy)?;
    }
    for entry in std::fs::read_dir(&root)?.flatten() {
        if entry.path() != folder {
            // A copy still running for an old CLI cannot be removed yet; the next start tries again.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(copy)
}

/// The `dendri-bridge` program, installed next to the app.
fn bridge_program() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe().context("could not find where Dendri is installed")?;
    let folder = exe.parent().context("Dendri's program has no folder")?;
    Ok(folder.join(format!("dendri-bridge{}", std::env::consts::EXE_SUFFIX)))
}
