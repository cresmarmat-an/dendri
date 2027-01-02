/*!
    The app: owns settings, background services and Dendri's windows (the dock,
    the prompt bar, the pointer layer and settings), routes background events to them and
    turns user actions into runs.
*/

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context as _;
use chrono::{NaiveDateTime, TimeDelta};
use dendri_agent::plans::{reminders::ReminderError, Reminder};
use dendri_agent::{
    AgentSettings, ControlSettings, History, ProviderStatus, RunEvent, Usage, UsageReading,
    UsageSource, UsageState,
};
use dendri_core::i18n::{in_language, t, ENGLISH};
use dendri_core::tr;
use dendri_core::{AppPaths, SettingsStore, Theme};
use dendri_desktop::speech::{Heard, Recognizer};
use dendri_desktop::when;
use dendri_desktop::EscapeWatch;
use egui::{ViewportCommand, ViewportId};

use crate::activity::{record_of, Activity, ActivitySettings, Source};
use crate::agenda::{Agenda, Due, Next, Presence};
use crate::alerts::{AlertAnswer, AlertSettings, Alerts};
use crate::attachments::{self, Attachment};
use crate::dock::{Dock, DockAction, DockView, Moved};
use crate::drawing_layer::{DrawingLayer, DrawingView};
use crate::events::{Notifier, RunProblem, UiEvent};
use crate::hearing_download::HearingDownload;
use crate::hotkeys::{HotkeyAction, Hotkeys};
use crate::look::Look;
use crate::narrator::{self, Narrator, SpeechSettings};
use crate::pace;
use crate::page::{Command, PageContext};
use crate::picker::Choice;
use crate::pointer_layer::{LayerView, PointerLayer};
use crate::prompt_bar::{PromptAction, PromptBar, PromptView};
use crate::saved_data::SavedData;
use crate::services::{RunSpec, Services};
use crate::settings_window::SettingsWindow;
use crate::sketch::{Sketch, SketchSettings};
use crate::start_guard::StartGuard;
use crate::state::{
    Conversation, ModelCatalog, Outcome, ProviderTest, Step, StepState, VoiceState,
};
use crate::task::Task;
use crate::ui_settings::{Setup, UiSettings, POINTER_SPEED_RANGE};
use crate::unfold::Origin;
use crate::usage;
use crate::voice::{follow_up, spoken_command, AfterHeard, Spoken, Talk, Voice, VoicePolicy};
use crate::welcome::WelcomeWindow;
use crate::workflows::{Workflow, WorkflowSettings};
use dendri_desktop::mouse_watch::MouseWatch;

/// How long Dendri's recognizer stays loaded unused when the wake phrase is off.
const HEARING_IDLE: Duration = Duration::from_secs(10 * 60);
/// How often Dendri looks whether its recognizer has been quiet that long.
const HEARING_CHECK_EVERY: Duration = Duration::from_secs(30);
/// Settings are written at most this often while they change.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/** How long after a request starts before moving the mouse stops it, so the
hand that just clicked Send can settle. */
const MOUSE_ARM_AFTER: Duration = Duration::from_millis(1200);
/// The folder in Dendri's data folder that the larger recognizer is downloaded to.
const HEARING_DIR: &str = "hearing";
/// How often new windows are re-checked for capture exclusion.
const SHIELD_INTERVAL: Duration = Duration::from_secs(1);
/** How long Dendri has to be quiet before the microphone opens again, so the
gap between two spoken sentences does not open it. */
const QUIET_BEFORE_LISTENING: Duration = Duration::from_millis(800);
/** Longest wait for words while Dendri works; a new session opens after it
for as long as the run goes on. */
const OVERHEAR_WAIT: Duration = Duration::from_secs(120);
/// How often the chosen model's program is checked to still be started ahead of time.
const WARM_CHECK: Duration = Duration::from_secs(30);
/// How often every program's usage limits are checked while Settings shows them.
const USAGE_WHILE_SHOWN: Duration = Duration::from_secs(60);
/// How often the chosen program's usage limits are checked otherwise, so Dendri can warn.
const USAGE_IN_BACKGROUND: Duration = Duration::from_secs(10 * 60);
/// How often the clock is checked for reminders and scheduled tasks.
const CLOCK_EVERY: Duration = Duration::from_secs(1);
/// How long a reminder waits when the user asks for it later.
const SNOOZE: TimeDelta = TimeDelta::minutes(10);
/// How soon after a run its program's usage limits are checked, once the run has been counted.
const USAGE_AFTER_RUN: Duration = Duration::from_secs(3);

pub struct DendriApp {
    paths: AppPaths,
    settings: SettingsStore,
    ui_settings: UiSettings,
    agent: AgentSettings,
    control: ControlSettings,
    look: Look,
    services: Services,
    catalog: ModelCatalog,
    /// The last provider tried from Settings > Providers.
    provider_test: ProviderTest,
    conversation: Conversation,
    events: Receiver<UiEvent>,
    hotkeys: Hotkeys,
    voice: Voice,
    /// Reads replies aloud.
    narrator: Narrator,
    speech: SpeechSettings,
    /// The running conversation, saved on disk and sent with each request so follow-ups make sense.
    history: History,
    /// The larger recognizer the user may download in Settings, Voice.
    hearing: HearingDownload,
    /// A summary of older conversation is being asked for in the background.
    summarizing: bool,
    /// Every task and what Dendri did for it, for Settings, History.
    activity: Activity,
    /// The file the notes, the conversation and the history are in.
    saved: SavedData,
    /// The request of the run that is going, as the user put it.
    asked: String,
    /// What started the run that is going, and when.
    run_source: Source,
    run_started: (SystemTime, Instant),
    /// Tasks that finished well this session, compared to offer saving one as a workflow.
    recent_tasks: crate::workflows::Recent,
    /// Saved workflows and their schedules.
    workflows: WorkflowSettings,
    /// Scheduled workflows that came due.
    agenda: Agenda,
    /// Reminders ringing now.
    ringing: Vec<Reminder>,
    /// When the clock was last checked for reminders and schedules.
    clock_checked: Option<Instant>,
    alerts: Alerts,
    /// None of Dendri's windows has the keyboard, so news needs a notification.
    away: bool,
    dock: Dock,
    prompt: PromptBar,
    pointer: PointerLayer,
    drawings: DrawingLayer,
    /// The user's own drawing on the screen.
    sketch: Sketch,
    /// Watches for Esc pressed twice while a run is going.
    escape: Option<EscapeWatch>,
    /// The Esc watch could not start, so it is not retried until the setting changes.
    escape_failed: bool,
    notifier: Notifier,
    settings_window: SettingsWindow,
    welcome: WelcomeWindow,
    /// A message at the bottom of the settings window.
    settings_notice: Option<String>,
    commands: Vec<Command>,
    /// Logs how smoothly each animation played.
    pace: pace::Watch,
    changed_at: Option<Instant>,
    last_shield: Option<Instant>,
    /// The model last readied ahead of a request, and when.
    warmed: Option<(String, String, Instant)>,
    /// The provider of the run under way, which its usage reports belong to.
    run_provider: String,
    /// The model of the run under way, for the history.
    run_model: String,
    /// The last state of each provider's limits, by provider and limit, so a warning comes once.
    usage_warned: std::collections::BTreeMap<(String, String), UsageState>,
    /// When each provider was last asked for its usage limits.
    usage_asked: std::collections::BTreeMap<String, Instant>,
    /// The current request was said, not typed, so the conversation goes on by voice.
    spoken: bool,
    /// Listen for the next words once Dendri has finished answering.
    reply_due: bool,
    /// A request said while the last run was stopped for it, sent once it ends.
    instead: Option<String>,
    /// The user typed words into the run under way, so any it never got are sent after it.
    typed_during_run: bool,
    /// Stops the run under way when the user moves their own mouse.
    mouse_watch: Option<MouseWatch>,
    /// Since when Dendri has been quiet, to open the microphone only after it is.
    quiet_since: Option<Instant>,
    /// Whether the prompt bar was open last frame, to load hearing as it opens.
    bar_was_open: bool,
    /// When Dendri last looked whether its hearing has been quiet long enough to let go.
    hearing_checked: Instant,
    /// Dendri's own recognizer is installed, which keeping the conversation going needs.
    offline_hearing: bool,
    /// When the process started; cleared once the first frame is drawn and its time logged.
    started: Option<Instant>,
    /// Notes that the renderer is still starting; cleared once frames are on screen.
    start_guard: Option<StartGuard>,
}

/// What the app needs to start, gathered before the window exists.
pub struct Startup {
    pub paths: AppPaths,
    pub settings: SettingsStore,
    pub look: Look,
    /// When `main` began, for the startup timings in the log.
    pub started: Instant,
    /// Cleared once the first frame has been presented, so a driver crash before that falls back.
    pub start_guard: StartGuard,
}

impl DendriApp {
    pub fn new(ctx: &egui::Context, startup: Startup) -> anyhow::Result<Self> {
        let Startup {
            paths,
            settings,
            look,
            started,
            start_guard,
        } = startup;
        let ui_settings: UiSettings = settings.get();
        let agent: AgentSettings = settings.get();
        let control: ControlSettings = settings.get();
        let speech: SpeechSettings = settings.get();
        dendri_desktop::show_own_windows_in_captures(control.include_own_ui_in_screenshots);
        look.apply(ctx);

        let (notifier, events) = Notifier::new(ctx.clone());
        let mut hotkeys = Hotkeys::new(notifier.clone());
        let voice = Voice::new(notifier.clone());
        // The wake phrase listens from the start; otherwise hearing loads when the prompt bar opens.
        if ui_settings.voice_recognizer == dendri_desktop::speech::Recognizer::Dendri
            && ui_settings.hands_free
        {
            dendri_desktop::speech::prepare_hearing();
        }
        hotkeys.apply(&shortcuts(&ui_settings));
        let saved = SavedData::open(&paths).context("could not make room for saved data")?;
        let kept: ActivitySettings = settings.get();
        let services = Services::start(
            paths.clone(),
            &saved.archive,
            kept.look_up,
            agent.clone(),
            paced(&control, &ui_settings),
            notifier.clone(),
        )?;
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            "services started"
        );
        let dock = Dock::new(&ui_settings);
        let sketch = Sketch::new(settings.get());
        let history = History::new(saved.archive.clone());
        let activity = Activity::new(saved.archive.clone());
        if let Err(error) = activity.tidy(kept.keep_for, when::seconds_now()) {
            tracing::warn!(%error, "could not delete older tasks from the history");
        }
        let hearing = HearingDownload::new(
            paths.data_dir().join(HEARING_DIR),
            dendri_voice::VoiceConfig::built_in()
                .ok()
                .and_then(|config| config.hearing.larger),
        );
        dendri_desktop::speech::use_larger_hearing(hearing.ready_dir());
        let alerts = Alerts::new(paths.data_dir(), notifier.clone());
        let workflows: WorkflowSettings = settings.get();
        services.planned.publish(workflows.in_words(when::today()));
        let catalog = ModelCatalog::with_cache(paths.models_cache_file());
        let mut app = Self {
            paths,
            settings,
            ui_settings,
            agent,
            control,
            look,
            services,
            catalog,
            provider_test: ProviderTest::default(),
            conversation: Conversation::default(),
            events,
            hotkeys,
            voice,
            narrator: Narrator::new(),
            speech,
            history,
            hearing,
            summarizing: false,
            activity,
            saved,
            asked: String::new(),
            run_source: Source::Asked,
            run_started: (SystemTime::now(), Instant::now()),
            recent_tasks: crate::workflows::Recent::default(),
            workflows,
            agenda: Agenda::default(),
            ringing: Vec::new(),
            clock_checked: None,
            alerts,
            away: false,
            dock,
            prompt: PromptBar::default(),
            pointer: PointerLayer::default(),
            drawings: DrawingLayer::default(),
            sketch,
            escape: None,
            escape_failed: false,
            notifier,
            settings_window: SettingsWindow::default(),
            welcome: WelcomeWindow::default(),
            settings_notice: None,
            commands: Vec::new(),
            pace: pace::Watch::new(dendri_desktop::pacing::refresh_period()),
            changed_at: None,
            last_shield: None,
            warmed: None,
            run_provider: String::new(),
            run_model: String::new(),
            usage_warned: std::collections::BTreeMap::new(),
            usage_asked: std::collections::BTreeMap::new(),
            spoken: false,
            reply_due: false,
            instead: None,
            typed_during_run: false,
            mouse_watch: None,
            quiet_since: None,
            bar_was_open: false,
            hearing_checked: Instant::now(),
            offline_hearing: dendri_desktop::speech::dendri_can_hear(),
            started: Some(started),
            start_guard: Some(start_guard),
        };
        app.refresh_models();
        if app.ui_settings.setup == Setup::Pending {
            app.welcome.show_window();
        }
        Ok(app)
    }

    fn refresh_models(&mut self) {
        self.services.refresh();
        let generation = self.services.generation();
        let providers = self
            .services
            .providers()
            .iter()
            .map(|provider| (provider.id(), provider.name(), provider.help()));
        self.catalog.reset(generation, providers);
    }

    /// Re-reads the cached sections after the settings window changed them.
    fn reload_sections(&mut self) {
        let language = std::mem::take(&mut self.ui_settings.language);
        self.ui_settings = self.settings.get();
        self.agent = self.settings.get();
        self.control = self.settings.get();
        self.speech = self.settings.get();
        self.services
            .past
            .allow(self.settings.get::<ActivitySettings>().look_up);
        if self.ui_settings.language != language {
            dendri_core::i18n::choose(&self.ui_settings.language);
            self.settings_window.forget_index();
        }
        self.reload_workflows();
        if self.look.reduce_motion != self.ui_settings.reduce_motion {
            self.look.reduce_motion = self.ui_settings.reduce_motion;
        }
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: UiEvent) {
        match event {
            UiEvent::Status {
                generation,
                provider,
                status,
            } => self.catalog.set_status(generation, &provider, status),
            UiEvent::Models {
                generation,
                provider,
                result,
            } => {
                self.catalog.set_models(generation, &provider, result);
                self.pick_first_model();
            }
            UiEvent::Listing {
                generation,
                provider,
                step,
            } => self.catalog.set_listing(generation, &provider, step),
            UiEvent::ProviderTested(result) => {
                self.provider_test = ProviderTest {
                    running: false,
                    result: Some(result),
                };
            }
            UiEvent::Usage { provider, result } => self.usage_checked(provider, result),
            UiEvent::Run(RunEvent::Usage(usage)) => self.usage_in_reply(usage),
            UiEvent::Run(run_event) => self.conversation.apply(run_event),
            UiEvent::RunFinished(result) => {
                self.mouse_watch = None;
                self.finished(result);
            }
            UiEvent::MouseMoved { run } => {
                if self.conversation.is_running() && self.conversation.run == run {
                    tracing::info!("the user took over with their mouse");
                    self.stop_run();
                }
            }
            UiEvent::HearingChanged => {
                dendri_desktop::speech::use_larger_hearing(self.hearing.ready_dir());
            }
            UiEvent::Summarized { job, result } => {
                self.summarizing = false;
                if let Ok(answer) = result {
                    self.history.apply_summary(&job, &answer, SystemTime::now());
                }
                // Exchanges folded while it ran are summed up next.
                self.summarize_older();
            }
            UiEvent::Approval { request, reply } => {
                self.announce(&narrator::spoken_question(&request.spoken));
                if self.away && self.settings.get::<AlertSettings>().asks {
                    self.alerts.asks(&request.summary);
                }
                self.conversation.ask(request, reply);
                self.prompt.show_bar();
                self.dock.wake();
                ctx.send_viewport_cmd_to(
                    PromptBar::id(),
                    ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
                );
            }
            UiEvent::Hotkey { id, pressed } => match (self.hotkeys.action(id), pressed) {
                (Some(HotkeyAction::Summon), true) => {
                    self.prompt.toggle();
                    self.dock.wake();
                }
                (Some(HotkeyAction::Stop), true) => self.stop_and_clear(),
                (Some(HotkeyAction::Clear), true) => self.clear_drawings(),
                (Some(HotkeyAction::Voice), true) => self.listen(Talk::Held),
                (Some(HotkeyAction::Voice), false) => self.voice.finish(&mut self.conversation),
                (Some(HotkeyAction::Selection), true) => {
                    self.services.take_selection(self.control.privacy_shield);
                }
                _ => {}
            },
            UiEvent::AlertAnswered(answer) => self.answered(answer),
            UiEvent::Selected(selected) => {
                match selected {
                    Ok(selection) => {
                        self.conversation.attachments = vec![Attachment::Selected(selection)];
                        self.conversation.error = None;
                    }
                    Err(nothing) => self.conversation.error = Some(nothing.message()),
                }
                self.prompt.show_bar();
                self.dock.wake();
            }
            UiEvent::EscapeTwice => self.stop_and_clear(),
            UiEvent::Heard { session, heard } => self.heard(session, heard),
            UiEvent::Woke { watch, result } => {
                if self.voice.woke(watch, result, &mut self.conversation) {
                    let pause = self.ui_settings.hands_free_pause();
                    self.listen(Talk::HandsFree { pause });
                }
            }
        }
    }

    /** What Esc twice and the stop shortcut do: Dendri stops and the screen is
    clear again, all with one press, whatever it was doing. */
    fn stop_and_clear(&mut self) {
        self.sketch.end();
        self.stop_run();
        self.clear_drawings();
    }

    /** Ends drawing as soon as the bar with its tools closes or Dendri needs the
    screen, so the pointer is never kept from the user's apps, and remembers the
    tool, color and thickness used last. */
    fn keep_sketch(&mut self) {
        if !self.sketch.is_on() {
            return;
        }
        if !self.prompt.open || self.conversation.is_running() {
            self.sketch.end();
        }
        self.sketch.keep_up(self.services.board());
        let used = self.sketch.settings();
        if self.settings.get::<SketchSettings>() != used {
            self.update_settings(|stored: &mut SketchSettings| *stored = used);
        }
    }

    /// Takes everything drawn off the screen. Needs no model, so it always works.
    fn clear_drawings(&mut self) {
        let count = self.services.board().erase_all(Instant::now());
        if count > 0 {
            tracing::info!(count, "the user cleared the drawings");
        }
    }

    /** Carries out a request that is only about the drawings, such as "clear
    the drawings" or "erase the arrow", without a model or a run, so it works
    during a task, with the usage limit reached and with no model at all. */
    fn obey_about_drawings(&mut self, words: &str) -> bool {
        let Some(answer) = self.services.board().obey(words, Instant::now()) else {
            return false;
        };
        tracing::info!("a request about the drawings was carried out without the model");
        // While a run works, the drawings leaving is answer enough; its own words stay.
        if !self.conversation.is_running() {
            self.conversation.answer(t(answer));
            // Dendri's voice speaks English.
            self.announce(answer);
        }
        true
    }

    /** Stops the run, any listening and any speech, so nothing said mid-sentence
    starts it again and Dendri goes quiet at once. What it drew stays, because
    the user may be reaching for what an arrow points at. */
    fn stop_run(&mut self) {
        self.mouse_watch = None;
        self.voice.cancel(&mut self.conversation);
        self.conversation.stop();
        self.narrator.stop();
    }

    /// Puts heard words in the draft, and into a run when they should go there now.
    fn heard(&mut self, session: u64, heard: Heard) {
        let policy = VoicePolicy {
            sends: self.ui_settings.voice_sends,
            act_while_talking: self.ui_settings.act_while_talking,
        };
        match self
            .voice
            .hear(session, heard, &mut self.conversation, policy)
        {
            AfterHeard::Nothing => {}
            AfterHeard::Send => match spoken_command(&self.conversation.draft, false) {
                // "Never mind" in place of a request sends nothing.
                Spoken::Stop => {
                    self.conversation.draft.clear();
                    self.voice.handed(true);
                }
                spoken => {
                    if let Spoken::Instead(request) = spoken {
                        self.conversation.draft = request;
                    }
                    self.spoken = true;
                    self.send();
                    self.voice.handed(self.conversation.is_running());
                }
            },
            AfterHeard::Add(words) => {
                let asking = self.conversation.approval.is_some();
                match spoken_command(&words, asking) {
                    Spoken::Stop => {
                        tracing::info!("stopped by voice");
                        self.stop_run();
                    }
                    Spoken::Answer(allowed) => {
                        if let Some(approval) = self.conversation.approval.take() {
                            approval.answer(allowed);
                        }
                        self.conversation.draft.clear();
                        self.voice.handed(true);
                    }
                    Spoken::Instead(request) => {
                        tracing::info!("a new request by voice replaces the one under way");
                        self.instead = Some(request);
                        self.stop_run();
                    }
                    Spoken::Words(words) => {
                        if !self.obey_about_drawings(&words) {
                            self.services.hear_more(&words);
                        }
                        self.conversation.draft.clear();
                        self.voice.handed(true);
                    }
                }
            }
        }
    }

    /**
        Keeps a spoken conversation going without the key, when that is on and
        Dendri's own recognizer, which works offline, is installed. While a run
        goes on, the microphone stays open for a stop, a new request or an
        answer; after Dendri has spoken, it opens once for the next words. It
        never stays open while Dendri talks, so Dendri does not hear itself.
    */
    fn converse(&mut self) {
        let settings = &self.ui_settings;
        let able = settings.keep_listening
            && settings.voice_recognizer == Recognizer::Dendri
            && self.offline_hearing;
        if !able || !self.spoken {
            self.reply_due = false;
            return;
        }
        if self.narrator.is_speaking() {
            self.quiet_since = None;
            if self.conversation.overhearing && !self.conversation.talking {
                self.voice.cancel(&mut self.conversation);
            }
            return;
        }
        let quiet = *self.quiet_since.get_or_insert_with(Instant::now);
        let busy = self.voice.is_listening()
            || self.conversation.voice.is_understanding()
            || matches!(self.conversation.voice, VoiceState::Problem(_));
        if busy || quiet.elapsed() < QUIET_BEFORE_LISTENING {
            return;
        }
        let pause = settings.hands_free_pause();
        if self.conversation.is_running() {
            if settings.act_while_talking {
                self.voice.use_recognizer(settings.voice_recognizer);
                let talk = Talk::Reply {
                    pause,
                    wait: OVERHEAR_WAIT,
                };
                self.voice.start(&mut self.conversation, talk);
                self.conversation.overhearing = self.voice.is_listening();
            }
        } else if std::mem::take(&mut self.reply_due) {
            let wait = settings.keep_listening_wait();
            self.listen(Talk::Reply { pause, wait });
        }
    }

    /** Ends the run. Words said during it that the model never got, because it
    finished first, become a follow-up: sent on, unless the user stopped the run. */
    fn finished(&mut self, result: Result<String, RunProblem>) {
        self.conversation.finish(result);
        self.keep_in_history();
        self.tell_finished();
        self.check_usage_after_run();
        // Listening only for a stop ends with the run, unless the user is talking now.
        if self.conversation.overhearing && !self.conversation.talking {
            self.voice.cancel(&mut self.conversation);
        }
        if let Some(request) = self.instead.take() {
            self.remember_turn();
            let _ = self.services.unheard();
            self.conversation.draft = request;
            self.send();
            return;
        }
        let conversation = &self.conversation;
        if let Some(problem) = conversation
            .error_aloud
            .as_deref()
            .or(conversation.error.as_deref())
        {
            let line = narrator::spoken_problem(problem);
            self.announce(&line);
        }
        let stopped = matches!(self.conversation.outcome, Some((Outcome::Stopped, _)));
        let answered = matches!(self.conversation.outcome, Some((Outcome::Finished, _)));
        self.services
            .board()
            .marks_answered(answered, Instant::now());
        if matches!(self.conversation.outcome, Some((Outcome::Failed, _))) {
            // With the usage limit reached or the connection lost, the model cannot tidy up.
            self.services
                .board()
                .let_go_since(self.run_started.1, Instant::now());
        }
        self.reply_due = self.spoken && !stopped;
        self.offer_workflow();
        self.remember_turn();
        let typed = std::mem::take(&mut self.typed_during_run);
        let Some(words) = self.services.unheard() else {
            return;
        };
        if self.voice.is_listening() && !typed {
            self.voice.keep(&words);
            return;
        }
        // Typed words always go on; a stop leaves them in the box instead.
        self.conversation.draft = follow_up(&words);
        if (typed || self.ui_settings.voice_sends) && !stopped {
            self.send();
        }
    }

    /// Shows a notification when a long task ends while the user is in another app.
    fn tell_finished(&self) {
        let took = self.run_started.1.elapsed();
        if !self.away || !self.settings.get::<AlertSettings>().tells_of(took) {
            return;
        }
        match self.conversation.outcome {
            Some((Outcome::Finished, _)) => {
                self.alerts.finished(true, &self.conversation.reply);
            }
            Some((Outcome::Failed, _)) => {
                let problem = self.conversation.error.as_deref().unwrap_or_default();
                self.alerts.finished(false, t(problem));
            }
            // The user stopped it themselves, or it never ran.
            Some((Outcome::Stopped, _)) | None => {}
        }
    }

    /// Adds the run that just ended to the history, unless the user keeps none.
    fn keep_in_history(&mut self) {
        let kept: ActivitySettings = self.settings.get();
        if !kept.keep {
            return;
        }
        let (at, since) = self.run_started;
        let at = at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        let record = record_of(
            &self.conversation,
            &self.asked,
            self.run_source,
            &self.run_model,
            at,
            since.elapsed(),
        );
        let Some(record) = record else {
            return;
        };
        let added = self
            .activity
            .add(&record)
            .and_then(|()| self.activity.tidy(kept.keep_for, when::seconds_now()));
        if let Err(error) = added {
            tracing::warn!(%error, "could not add to the history");
        }
    }

    /** Offers to save the task that just finished when the same tools did an
    earlier task too. Failed, stopped and workflow runs are not counted. */
    fn offer_workflow(&mut self) {
        let finished = matches!(self.conversation.outcome, Some((Outcome::Finished, _)));
        if self.run_source != Source::Asked || !finished || self.conversation.error.is_some() {
            return;
        }
        if !self.workflows.offer {
            return;
        }
        let steps: Vec<&Step> = self
            .conversation
            .steps()
            .filter(|step| step.state == StepState::Done)
            .collect();
        let task = crate::workflows::Finished {
            request: self.asked.clone(),
            tools: steps.iter().map(|step| step.tool.clone()).collect(),
            steps: steps.iter().map(|step| step.label().to_owned()).collect(),
        };
        self.conversation.workflow_offer = self.recent_tasks.add(task, &self.workflows);
    }

    /// Saves the offered workflow, or remembers that the user does not want it.
    fn keep_workflow(&mut self, keep: bool) {
        let Some(offer) = self.conversation.workflow_offer.take() else {
            return;
        };
        self.update_settings(|workflows: &mut WorkflowSettings| {
            if keep {
                workflows.saved.push(offer);
            } else {
                workflows.declined.push(offer.shape());
            }
        });
        self.reload_workflows();
        if keep {
            self.conversation.reply =
                t("Saved. You can run it with new details in Settings, Workflows.").to_owned();
        }
    }

    /** Keeps the finished exchange for the next request. A stopped run is kept
    too, so "carry on" knows what to carry on with; a failed one is not. */
    fn remember_turn(&mut self) {
        let asked = std::mem::take(&mut self.asked);
        let reply = match self.conversation.outcome {
            Some((Outcome::Finished, _)) => self.conversation.reply.clone(),
            Some((Outcome::Stopped, _)) => {
                format!(
                    "{} (The user stopped this.)",
                    self.conversation.reply.trim()
                )
            }
            _ => return,
        };
        if self.agent.remember_conversation {
            self.history.remember(&asked, &reply, SystemTime::now());
            self.summarize_older();
        }
    }

    /** Asks the model in the background, after the reply is done, to sum up
    exchanges folded out of the whole-text window. One at a time; a failure
    leaves their trimmed lines in place and is tried again after the next reply. */
    fn summarize_older(&mut self) {
        if self.summarizing || !self.agent.remember_conversation || self.conversation.is_running() {
            return;
        }
        if self.agent.provider.is_empty() || self.agent.model.is_empty() {
            return;
        }
        let Some(job) = self.history.summary_job() else {
            return;
        };
        self.summarizing = true;
        self.services
            .summarize(&self.agent.provider, &self.agent.model, job);
    }

    /** Starts listening with the bar open, so the words show as they are heard.
    Talking to Dendri cuts off whatever it was saying. */
    fn listen(&mut self, talk: Talk) {
        self.narrator.stop();
        self.voice.use_recognizer(self.ui_settings.voice_recognizer);
        self.voice.start(&mut self.conversation, talk);
        self.prompt.show_bar();
        self.dock.wake();
    }

    fn run_commands(&mut self, ctx: &egui::Context) {
        for command in std::mem::take(&mut self.commands) {
            match command {
                Command::RefreshModels => {
                    self.usage_asked.clear();
                    self.refresh_models();
                }
                Command::RebuildProviders => {
                    self.services.rebuild(self.agent.clone());
                    // The rebuilt providers start their programs afresh.
                    self.warmed = None;
                    self.usage_asked.clear();
                    self.refresh_models();
                }
                Command::CheckUsage => self.usage_asked.clear(),
                Command::ApplyControl => {
                    dendri_desktop::show_own_windows_in_captures(
                        self.control.include_own_ui_in_screenshots,
                    );
                    self.services
                        .set_control(paced(&self.control, &self.ui_settings));
                }
                Command::ApplyHotkeys => self.hotkeys.apply(&shortcuts(&self.ui_settings)),
                Command::ReloadLook => self.reload_look(ctx),
                Command::SpeakSample => self.narrator.sample(&self.speech),
                Command::HearVoice(voice) => self.narrator.sample(&SpeechSettings {
                    voice,
                    ..self.speech.clone()
                }),
                Command::DownloadHearing => self.services.download_hearing(&self.hearing),
                Command::CancelHearing => self.hearing.cancel(),
                Command::RemoveHearing => {
                    if let Err(error) = self.hearing.remove() {
                        tracing::warn!(%error, "could not delete the larger recognizer");
                    }
                    dendri_desktop::speech::use_larger_hearing(None);
                }
                Command::RunWorkflow(task) => {
                    if self.conversation.is_running() {
                        self.conversation.error =
                            Some("Dendri is busy. Run the workflow when it finishes.".into());
                    } else {
                        self.start(*task);
                    }
                    self.prompt.show_bar();
                }
                Command::TestProvider(test) => {
                    let (profile, key) = *test;
                    self.provider_test = ProviderTest {
                        running: true,
                        result: None,
                    };
                    self.services.test_provider(profile, key);
                }
                Command::ForgetProviderTest => self.provider_test = ProviderTest::default(),
                Command::OpenPage(id) => self.settings_window.show_page(id),
                Command::OpenPrompt => {
                    self.prompt.show_bar();
                    self.dock.wake();
                }
                Command::Draft(request) => {
                    self.conversation.draft = request;
                    self.prompt.show_bar();
                    self.dock.wake();
                }
                Command::ShowWelcome => self.welcome.show_window(),
                Command::Quit => {
                    self.save_now();
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
    }

    fn reload_look(&mut self, ctx: &egui::Context) {
        let shade = self.ui_settings.look.shade(ctx.system_theme());
        let theme = Theme::load(
            shade,
            &self.paths.theme_file(),
            &self.paths.dark_theme_file(),
        );
        self.look.shade = shade;
        match theme {
            Ok(theme) => self.look.theme = theme,
            Err(error) => {
                tracing::warn!(%error, "theme file has a problem; keeping the current look");
                self.conversation.error = Some(tr!("Theme file not loaded: {}", error));
            }
        }
        self.look.reduce_motion = self.ui_settings.reduce_motion;
        self.look.apply(ctx);
    }

    /** Starts a run with the draft and what is attached, whether it was typed or
    said. While a run works, they go to it instead, as words the user added. */
    fn send(&mut self) {
        let words = self.conversation.draft.trim().to_owned();
        if words.is_empty() {
            return;
        }
        if self.conversation.attachments.is_empty() && self.obey_about_drawings(&words) {
            self.conversation.draft.clear();
            return;
        }
        let attached = &self.conversation.attachments;
        let task = Task {
            prompt: attachments::with_request(&words, attached),
            asked: attachments::in_short(&words, attached),
            source: Source::Asked,
        };
        let files = attachments::paths(attached);
        if self.conversation.is_running() {
            self.services.handed.add(files);
            self.add_to_run(task);
            self.conversation.attachments.clear();
            return;
        }
        let about_text = attached
            .iter()
            .any(|attachment| matches!(attachment, Attachment::Selected(_)));
        // Files from the last request stay handed over, for "now rename them".
        if !files.is_empty() {
            self.services.handed.set(files);
        }
        if self.start(task) {
            self.conversation.draft.clear();
            self.conversation.attachments.clear();
            self.conversation.offers_copy = about_text;
        }
    }

    /// Starts a run with `task`, and returns whether it started.
    fn start(&mut self, task: Task) -> bool {
        if self.obey_about_drawings(&task.prompt) {
            return true;
        }
        if self.agent.provider.is_empty() || self.agent.model.is_empty() {
            self.conversation.error = Some("Choose a model in Settings > Models first.".into());
            return false;
        }
        // A scheduled task stands alone; what was talked about last has no bearing on it.
        let mut request = if self.agent.remember_conversation && task.source != Source::Schedule {
            self.history.with_context(&task.prompt, SystemTime::now())
        } else {
            task.prompt.clone()
        };
        if let Some(note) = self.services.board().note(Instant::now()) {
            request = format!("{note}\n\n{request}");
        }
        let now = when::now();
        let spec = RunSpec {
            provider: self.agent.provider.clone(),
            model: self.agent.model.clone(),
            prompt: format!("(It is {}.)\n\n{request}", now.format("%A, %Y-%m-%d %H:%M")),
            mode: self.control.mode,
            quick: dendri_agent::quick::parse(&task.prompt, now),
        };
        match self.services.run(spec) {
            Ok(cancel) => {
                self.run_provider.clone_from(&self.agent.provider);
                self.run_model.clone_from(&self.agent.model);
                self.run_source = task.source;
                self.run_started = (SystemTime::now(), Instant::now());
                self.narrator.begin(self.speech.speaks(), &self.speech);
                self.asked = task.asked;
                self.conversation.begin(cancel);
                self.watch_mouse();
                true
            }
            Err(error) => {
                self.conversation.error = Some(error);
                false
            }
        }
    }

    /** Starts watching for the user's own mouse during the run that just began,
    when they want reaching for it to stop Dendri. */
    fn watch_mouse(&mut self) {
        if !self.control.stop_on_mouse || self.control.take_back_distance == 0 {
            self.mouse_watch = None;
            return;
        }
        let notifier = self.notifier.clone();
        let run = self.conversation.run;
        self.mouse_watch = Some(MouseWatch::start(
            self.control.take_back_distance,
            MOUSE_ARM_AFTER,
            Box::new(move || notifier.send(UiEvent::MouseMoved { run })),
        ));
    }

    /** Hands typed words to the run under way with the model's next step. If
    the run ends before another step, they become the next request. */
    fn add_to_run(&mut self, task: Task) {
        tracing::info!(
            characters = task.prompt.chars().count(),
            "typed words added to the run under way"
        );
        self.services.hear_more(&task.prompt);
        self.conversation.added.push(task.asked);
        self.conversation.draft.clear();
        self.typed_during_run = true;
    }

    fn choose(&mut self, choice: Choice) {
        let Choice { provider, model } = choice;
        self.update_settings(|agent: &mut AgentSettings| {
            agent.provider = provider;
            agent.model = model;
        });
        self.agent = self.settings.get();
        self.conversation.error = None;
    }

    /** On first launch nothing is chosen yet, so the first model a working
    provider reports is picked for the user; they can change it in Settings. */
    fn pick_first_model(&mut self) {
        if !self.agent.provider.is_empty() {
            return;
        }
        if let Some(choice) = self.catalog.first_model() {
            self.choose(choice);
        }
    }

    fn update_settings<S: dendri_core::SettingsSection>(&mut self, change: impl FnOnce(&mut S)) {
        if let Err(error) = self.settings.update(change) {
            tracing::error!(%error, "could not store a setting");
        }
    }

    fn remember_dock(&mut self, moved: Moved) {
        let screen = self.dock.screen();
        self.update_settings(|ui: &mut UiSettings| {
            ui.dock_side = moved.side;
            ui.dock_y = moved.y;
            ui.last_screen = [screen.x, screen.y];
        });
        self.ui_settings = self.settings.get();
    }

    fn save_soon(&mut self) {
        if !self.settings.is_dirty() {
            return;
        }
        let since = *self.changed_at.get_or_insert_with(Instant::now);
        if since.elapsed() >= SAVE_DELAY {
            self.save_now();
        }
    }

    fn save_now(&mut self) {
        self.changed_at = None;
        if !self.settings.is_dirty() {
            return;
        }
        if let Err(error) = self.settings.save() {
            tracing::error!(%error, "could not save settings");
        }
    }

    /** Marks every Dendri window as hidden from screen capture and strips the system
    frame from the frameless ones, including windows opened since the last pass. */
    fn shield(&mut self, force: bool) {
        let due = self
            .last_shield
            .is_none_or(|last| last.elapsed() >= SHIELD_INTERVAL);
        if force || due {
            dendri_desktop::exclude_own_windows_from_capture();
            dendri_desktop::guard_frameless_windows();
            self.last_shield = Some(Instant::now());
        }
    }

    /** Keeps the chosen model's program started ahead of time, so a request
    does not wait for it: asked again when the model changes and every so
    often after, which also replaces one that stopped. Nothing is started
    while a run uses the program. */
    fn keep_warm(&mut self) {
        let (provider, model) = (&self.agent.provider, &self.agent.model);
        if provider.is_empty()
            || model.is_empty()
            || self.conversation.is_running()
            || self.catalog.programs_listing()
        {
            return;
        }
        let current = self
            .warmed
            .as_ref()
            .is_some_and(|(warm_provider, warm_model, at)| {
                warm_provider == provider && warm_model == model && at.elapsed() < WARM_CHECK
            });
        if current {
            return;
        }
        self.services.warm_up(provider, model);
        self.warmed = Some((provider.clone(), model.clone(), Instant::now()));
    }

    /** Holds Dendri's recognizer only while it may be needed. It loads as the
    prompt bar opens, so it is ready by the time the user reaches for the mic, and
    it is let go after `HEARING_IDLE` unused, unless the wake phrase listens all
    the time. A shortcut pressed while it is unloaded loads it then, which takes a
    moment the first time. Dendri's voice gets ready with it, and lets itself go. */
    fn keep_hearing_light(&mut self) {
        let own = self.ui_settings.voice_recognizer == dendri_desktop::speech::Recognizer::Dendri;
        let opened = self.prompt.open && !self.bar_was_open;
        self.bar_was_open = self.prompt.open;
        if own && opened {
            dendri_desktop::speech::prepare_hearing();
        }
        if opened {
            self.narrator.get_ready(&self.speech);
        }
        if self.hearing_checked.elapsed() < HEARING_CHECK_EVERY {
            return;
        }
        self.hearing_checked = Instant::now();
        let in_use = self.ui_settings.hands_free
            || self.voice.is_listening()
            || self.conversation.voice.is_understanding();
        if !in_use {
            dendri_desktop::speech::release_hearing_after(HEARING_IDLE);
        }
    }

    /** Keeps every program's usage limits current: each one while Settings
    shows them, and the chosen one every so often otherwise, so Dendri can warn
    before a limit stops the user. A program is asked again only once its last
    answer is in. */
    fn keep_usage_current(&mut self) {
        // Model programs start one at a time first; a usage check now would start one more.
        if self.catalog.programs_listing() {
            return;
        }
        let shown = self.settings_window.showing("models");
        let now = Instant::now();
        let due: Vec<String> = self
            .catalog
            .entries
            .iter()
            .filter(|entry| {
                entry.help.usage == UsageSource::Asked
                    && matches!(
                        entry.status,
                        Some(ProviderStatus::Ready { .. } | ProviderStatus::NeedsSetup { .. })
                    )
                    && !self.catalog.checking.contains(&entry.id)
            })
            .filter(|entry| {
                let every = if shown {
                    USAGE_WHILE_SHOWN
                } else if entry.id == self.agent.provider {
                    USAGE_IN_BACKGROUND
                } else {
                    return false;
                };
                self.usage_asked
                    .get(&entry.id)
                    .is_none_or(|asked| now.duration_since(*asked) >= every)
            })
            .map(|entry| entry.id.clone())
            .collect();
        for provider in due {
            self.services.check_usage(&provider);
            self.usage_asked.insert(provider.clone(), now);
            self.catalog.checking.insert(provider);
        }
    }

    /// Has the run's program asked for its usage limits shortly, since the run used some.
    fn check_usage_after_run(&mut self) {
        let provider = self.run_provider.clone();
        match Instant::now().checked_sub(USAGE_IN_BACKGROUND.saturating_sub(USAGE_AFTER_RUN)) {
            Some(as_if_asked) => self.usage_asked.insert(provider, as_if_asked),
            None => self.usage_asked.remove(&provider),
        };
    }

    /// A program answered with its usage limits: kept for Settings, and a warning when one got close.
    fn usage_checked(&mut self, provider: String, result: Result<UsageReading, String>) {
        let limits: Vec<Usage> = result
            .as_ref()
            .map(|reading| reading.limits().to_vec())
            .unwrap_or_default();
        self.catalog
            .usage_checked(&provider, result, SystemTime::now());
        // Only the program the user is working with warns; the rest wait in Settings.
        let in_use = provider == self.agent.provider
            || (self.conversation.is_running() && provider == self.run_provider);
        self.warn_about_limits(&provider, &limits, in_use);
    }

    /// A limit that came with a reply during the run.
    fn usage_in_reply(&mut self, usage: Usage) {
        let provider = self.run_provider.clone();
        self.catalog
            .usage_in_reply(&provider, usage.clone(), SystemTime::now());
        self.warn_about_limits(&provider, &[usage], true);
    }

    /** Warns, on screen and aloud, when one of a provider's limits has become
    close or reached since last seen, so the user knows when to stop. The
    tightest such limit is the one said; each limit warns once per state. */
    fn warn_about_limits(&mut self, provider: &str, limits: &[Usage], in_use: bool) {
        // A program not in use is not warned about, so switching to it later still warns.
        if !in_use {
            return;
        }
        let mut newly = Vec::new();
        for limit in limits {
            let key = (provider.to_owned(), limit.limit.clone());
            let before = self.usage_warned.insert(key, limit.state);
            if limit.state > before.unwrap_or(UsageState::Fine) {
                newly.push(limit.clone());
            }
        }
        let Some(limit) = dendri_agent::usage::tightest(&newly) else {
            return;
        };
        let name = self
            .catalog
            .entries
            .iter()
            .find(|entry| entry.id == provider)
            .map_or_else(|| provider.to_owned(), |entry| entry.name.clone());
        let now = SystemTime::now();
        if let Some(line) = usage::warning(&name, limit, now) {
            tracing::warn!(%line, "usage limit");
            self.conversation.usage_notice = Some((line, limit.state == UsageState::Reached));
            // Dendri's voice speaks English.
            if let Some(spoken) = in_language(ENGLISH, || usage::warning(&name, limit, now)) {
                self.announce(&spoken);
            }
        }
    }

    /// Says one line outside the reply, unless the microphone is open for a request.
    fn announce(&mut self, line: &str) {
        if !self.hears_request() {
            self.narrator.announce(line, &self.speech);
        }
    }

    /** Whether the microphone is open for the user's words now, so Dendri keeps
    quiet. Listening only for a stop gives way to Dendri until the user talks. */
    fn hears_request(&self) -> bool {
        self.voice.is_listening() && (!self.conversation.overhearing || self.conversation.talking)
    }

    /** Hands new sentences of the reply to the narrator. Nothing is spoken while
    the microphone is open for a request, so Dendri never hears itself. */
    fn narrate(&mut self) {
        if self.hears_request() {
            return;
        }
        let complete = !self.conversation.is_running();
        self.narrator
            .follow(&self.conversation.reply, complete, &self.speech);
    }

    /** Watches for Esc pressed twice only while a run is going, Dendri is
    talking, the user draws or a drawing is on the screen, so the keyboard is never observed when there is nothing to stop. */
    fn watch_escape(&mut self) {
        let busy = self.conversation.is_running()
            || self.narrator.is_speaking()
            || self.sketch.is_on()
            || self.services.board().any_shown();
        let wanted = self.ui_settings.escape_twice_stops && busy;
        if !self.ui_settings.escape_twice_stops {
            self.escape_failed = false;
        }
        if !wanted {
            self.escape = None;
            return;
        }
        if self.escape.is_some() || self.escape_failed {
            return;
        }
        let notifier = self.notifier.clone();
        let window = Duration::from_millis(self.ui_settings.escape_twice_ms);
        match EscapeWatch::start(window, move || notifier.send(UiEvent::EscapeTwice)) {
            Ok(watch) => self.escape = Some(watch),
            Err(error) => {
                tracing::warn!(%error, "Esc twice will not stop runs");
                self.escape_failed = true;
            }
        }
    }

    /// Holds dropped files for the next request, with the bar open to say what to do with them.
    fn attach(&mut self, files: Vec<PathBuf>) {
        attachments::add_files(&mut self.conversation.attachments, files);
        self.prompt.show_bar();
        self.dock.wake();
    }

    fn reload_workflows(&mut self) {
        self.workflows = self.settings.get();
        self.agenda.keep_to(&self.workflows);
        self.services
            .planned
            .publish(self.workflows.in_words(when::today()));
    }

    /** Looks at the clock once a second: rings reminders that are due and takes
    up scheduled tasks. Dendri's own idle motion already wakes the app that often. */
    fn check_clock(&mut self) {
        if self
            .clock_checked
            .is_some_and(|checked| checked.elapsed() < CLOCK_EVERY)
        {
            return;
        }
        self.clock_checked = Some(Instant::now());
        let now = when::now();
        self.take_planned(now);
        for reminder in self.services.reminders.start_ringing(now) {
            self.alerts.reminder(reminder.id, &reminder.text);
            let line = in_language(ENGLISH, || tr!("Reminder: {}", reminder.text));
            self.announce(&line);
            self.prompt.show_quietly();
            self.dock.wake();
        }
        self.ringing = self.services.reminders.ringing();
        let mut workflows = self.workflows.clone();
        let news = Agenda::has_news(&workflows, now);
        let free = !self.conversation.is_running() && self.conversation.draft.is_empty();
        let next = self.agenda.look(&mut workflows, now, Presence::now, free);
        if news {
            self.update_settings(|stored: &mut WorkflowSettings| *stored = workflows);
            self.reload_workflows();
        }
        for next in next {
            match next {
                Next::Ask(due) => {
                    self.alerts.time_for(due.id, &due.task);
                    self.prompt.show_quietly();
                    self.dock.wake();
                }
                Next::Start(id) => self.start_scheduled(id),
            }
        }
    }

    /// Keeps the tasks the model was asked to schedule with the saved workflows.
    fn take_planned(&mut self, now: NaiveDateTime) {
        let planned = self.services.planned.take();
        if planned.is_empty() {
            return;
        }
        self.update_settings(|workflows: &mut WorkflowSettings| {
            for task in planned {
                let workflow = Workflow::written(&task.request);
                workflows.plan(workflow, task.timing, task.ask_first, now);
            }
        });
        self.reload_workflows();
    }

    fn start_scheduled(&mut self, id: u64) {
        let Some(workflow) = self.workflows.scheduled(id) else {
            return;
        };
        let task = workflow.task(&[], Source::Schedule);
        self.spoken = false;
        self.start(task);
        self.prompt.show_quietly();
    }

    /// Carries out what the user pressed on a notification or its bubble.
    fn answered(&mut self, answer: AlertAnswer) {
        let reminders = self.services.reminders.clone();
        let result = match answer {
            AlertAnswer::Open => {
                self.prompt.show_bar();
                self.dock.wake();
                Ok(())
            }
            AlertAnswer::ReminderDone(id) => reminders.done(id, when::now()),
            AlertAnswer::ReminderLater(id) => reminders.snooze(id, SNOOZE, when::now()),
            AlertAnswer::StartTask(id) => {
                if self.conversation.is_running() {
                    self.conversation.error =
                        Some("Dendri is busy. Start this when it finishes.".into());
                    self.prompt.show_bar();
                } else {
                    self.agenda.drop_task(id);
                    self.start_scheduled(id);
                }
                Ok(())
            }
            AlertAnswer::SkipTask(id) => {
                self.agenda.drop_task(id);
                Ok(())
            }
        };
        self.ringing = reminders.ringing();
        match result {
            // Answered in the bubble already, and then again on the notification.
            Ok(()) | Err(ReminderError::Unknown(_)) => {}
            Err(error) => self.conversation.error = Some(error.to_string()),
        }
    }

    fn handle_prompt(&mut self, actions: Vec<PromptAction>) {
        for action in actions {
            match action {
                PromptAction::Send => {
                    self.spoken = false;
                    self.send();
                }
                PromptAction::Stop => self.stop_run(),
                PromptAction::OpenSettings => {
                    // The drawing layer would be in front of the window.
                    self.sketch.end();
                    self.settings_window.show_window();
                }
                PromptAction::Close => self.prompt.close(),
                PromptAction::OpenModels => {
                    self.sketch.end();
                    self.settings_window.show_page("models");
                }
                PromptAction::Answer(allowed) => {
                    if let Some(approval) = self.conversation.approval.take() {
                        approval.answer(allowed);
                    }
                }
                PromptAction::ToggleVoice => {
                    if self.voice.is_listening() {
                        self.voice.finish(&mut self.conversation);
                    } else {
                        self.listen(Talk::Held);
                    }
                }
                PromptAction::FixVoice(page) => {
                    self.conversation.voice = VoiceState::Off;
                    if let Err(error) = dendri_desktop::launch::open(page) {
                        self.conversation.error =
                            Some(tr!("Windows settings did not open: {}", error));
                    }
                }
                PromptAction::DismissVoice => self.conversation.voice = VoiceState::Off,
                PromptAction::KeepWorkflow(keep) => self.keep_workflow(keep),
                PromptAction::Attach(files) => self.attach(files),
                PromptAction::Detach => self.conversation.attachments.clear(),
                PromptAction::Suggested(suggestion) => {
                    self.conversation.draft = t(suggestion.words).to_owned();
                    if suggestion.sends {
                        self.spoken = false;
                        self.send();
                    } else {
                        self.conversation.draft.push(' ');
                        self.prompt.show_bar();
                    }
                }
                PromptAction::Answered(answer) => self.answered(answer),
                PromptAction::ClearDrawings => self.clear_drawings(),
                PromptAction::ToggleSketch => {
                    if self.sketch.is_on() {
                        self.sketch.end();
                    } else {
                        self.sketch.start();
                    }
                    // The next thing the user does is ask about it.
                    self.prompt.show_bar();
                }
            }
        }
    }
}

impl eframe::App for DendriApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(ctx, event);
        }
        self.run_commands(ctx);
        // The look follows the setting, and Windows when the setting says so.
        if self.look.shade != self.ui_settings.look.shade(ctx.system_theme()) {
            self.reload_look(ctx);
        }
        self.away = ctx.input(|input| {
            !input
                .raw
                .viewports
                .values()
                .any(|window| window.focused == Some(true))
        });
        self.check_clock();
        self.watch_escape();
        self.narrate();
        self.converse();
        self.voice
            .keep_watch(&mut self.conversation, self.ui_settings.listening_for());
        self.voice.sample_mic(&mut self.conversation);
        // Listening only for a stop holds actions back only while the user talks.
        let talking = self.voice.is_listening()
            && (!self.conversation.overhearing || self.conversation.talking);
        let holds_actions =
            self.ui_settings.act_while_talking && !self.ui_settings.act_before_quiet;
        self.services.set_talking(holds_actions && talking);
        // Only Windows draws the pointer layer, so only there do actions wait for it.
        self.services
            .set_pointer_shown(cfg!(windows) && self.ui_settings.show_pointer);
        self.save_soon();
        self.shield(false);
        self.keep_warm();
        self.keep_usage_current();
        self.keep_hearing_light();
        if self.settings.is_dirty() {
            ctx.request_repaint_after(SAVE_DELAY);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(started) = self.started.take() {
            tracing::info!(
                elapsed_ms = started.elapsed().as_millis(),
                "first frame drawn"
            );
        } else if let Some(guard) = self.start_guard.take() {
            // The first frame has been presented by now, so the renderer works on this PC.
            guard.finished();
            tracing::info!("the renderer is presenting frames");
        }
        let ctx = ui.ctx().clone();
        let was_open = (
            self.prompt.open,
            self.settings_window.open,
            self.welcome.open,
            self.pointer.open,
            self.drawings.is_open(),
        );

        let drawings = self.services.board().any_shown();
        let view = DockView {
            look: &self.look,
            settings: &self.ui_settings,
            conversation: &self.conversation,
            prompt_open: self.prompt.open,
            mode: self.control.mode,
            speaking: self.narrator.is_audible(),
            drawings,
        };
        let (action, moved) = self.dock.show(ui, &view);
        match action {
            Some(DockAction::TogglePrompt) => self.prompt.toggle(),
            Some(DockAction::OpenSettings) => {
                self.sketch.end();
                self.settings_window.show_window();
            }
            Some(DockAction::ClearDrawings) => self.clear_drawings(),
            Some(DockAction::Attach(files)) => self.attach(files),
            None => {}
        }
        if let Some(moved) = moved {
            self.remember_dock(moved);
        }

        let stop_keys = self.ui_settings.stop_keys();
        let tasks: Vec<Due> = self.agenda.asking().cloned().collect();
        let prompt_view = PromptView {
            look: &self.look,
            conversation: &mut self.conversation,
            agent: &self.agent,
            mode: self.control.mode,
            stop_keys: &stop_keys,
            voice_hotkey: &self.ui_settings.voice_hotkey,
            show_glimpse: self.ui_settings.show_glimpse,
            setup_problem: self.services.bridge_error.as_deref(),
            speech: &self.speech,
            anchor: self.dock.window_rect(&self.ui_settings),
            body: self.dock.body(),
            side: self.ui_settings.dock_side,
            screen: self.dock.screen(),
            width: self.ui_settings.prompt_width,
            reminders: &self.ringing,
            tasks: &tasks,
            drawings,
            sketch: &self.sketch,
            board: self.services.board(),
        };
        let actions = self.prompt.show(&ctx, prompt_view);
        self.handle_prompt(actions);
        self.keep_sketch();

        let drawing_view = DrawingView {
            look: &self.look,
            settings: &self.ui_settings,
            board: self.services.board(),
            sketch: &self.sketch,
            hold: self.narrator.is_speaking(),
            hand_at: &|spot| self.pointer.stands_at(spot),
        };
        let pen = self.drawings.show(&ctx, &drawing_view);

        let layer_view = LayerView {
            look: &self.look,
            conversation: &self.conversation,
            enabled: self.ui_settings.show_pointer,
            pen,
            pointer_speed: self.ui_settings.pointer_speed,
            home: Some(
                self.dock
                    .home_pixels(&self.ui_settings, ctx.pixels_per_point()),
            ),
        };
        if let Some(call) = self.pointer.show(&ctx, layer_view) {
            self.services.pointer_reached(call);
        }

        if self.settings_window.is_shown() || self.welcome.open {
            let origin = match self.prompt.settings_button() {
                Some(button) => Origin::Button(button),
                None => {
                    let (middle, girth) = self.dock.body();
                    Origin::Dendri(middle, girth)
                }
            };
            let dendri = self.dock.window_rect(&self.ui_settings);
            let mut page = PageContext {
                look: &self.look,
                settings: &mut self.settings,
                catalog: &self.catalog,
                paths: &self.paths,
                hotkey_problems: &self.hotkeys.problems,
                bridge_error: self.services.bridge_error.as_deref(),
                provider_test: (self.provider_test != ProviderTest::default())
                    .then_some(&self.provider_test),
                memory: &self.services.memory,
                history: &self.history,
                activity: &self.activity,
                saved: &self.saved,
                voices: dendri_desktop::speaker::voices,
                reminders: &self.services.reminders,
                hearing: &self.hearing,
                commands: &mut self.commands,
                notice: &mut self.settings_notice,
            };
            let screen = self.dock.screen();
            self.settings_window
                .show(&ctx, &mut page, screen, origin, dendri);
            self.welcome.show(&ctx, &mut page, screen);
            if self.settings.is_dirty() {
                self.reload_sections();
            }
        }

        let motion = self
            .settings_window
            .motion()
            .or_else(|| self.prompt.motion());
        self.pace.frame(&ctx, motion);

        let now_open = (
            self.prompt.open,
            self.settings_window.open,
            self.welcome.open,
            self.pointer.open,
            self.drawings.is_open(),
        );
        if now_open != was_open {
            // A window that opened this frame needs its capture exclusion as soon as it exists.
            ctx.request_repaint();
            self.shield(true);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl Drop for DendriApp {
    fn drop(&mut self) {
        self.voice.finish(&mut self.conversation);
        self.conversation.stop();
        self.save_now();
    }
}

/** The control settings with actions waiting long enough for Dendri's pointer
at the pace the user chose, so a slowed pointer still arrives before it acts. */
fn paced(control: &ControlSettings, ui: &UiSettings) -> ControlSettings {
    let speed = ui
        .pointer_speed
        .clamp(*POINTER_SPEED_RANGE.start(), *POINTER_SPEED_RANGE.end());
    let wait = (f64::from(control.pointer_wait_ms) / f64::from(speed)).round();
    ControlSettings {
        pointer_wait_ms: wait.clamp(0.0, f64::from(u32::MAX)) as u32,
        ..control.clone()
    }
}

/// Every shortcut in `settings` with what it does.
fn shortcuts(settings: &UiSettings) -> [(&str, HotkeyAction); HotkeyAction::ALL.len()] {
    HotkeyAction::ALL.map(|action| (action.combo(settings), action))
}
