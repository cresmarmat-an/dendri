use dendri_core::tr;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use dendri_agent::{
    ApprovalRequest, Glimpse, Mark, MarkStage, ModelInfo, ProviderHelp, ProviderStatus, RunEvent,
    Usage, UsageReading,
};
use dendri_desktop::speech::VoiceProblem;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::attachments::Attachment;
use crate::events::{ListingStep, RunProblem};
use crate::usage::Reported;

/// A provider's live model list.
#[derive(Debug, Clone, PartialEq)]
pub enum Models {
    Loading,
    Ready(Vec<ModelInfo>),
    Failed(String),
    /// The provider is missing, so it was never asked.
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct ProviderEntry {
    pub id: String,
    pub name: String,
    pub status: Option<ProviderStatus>,
    pub models: Models,
    /// Where to install it and how to sign in, for the setup buttons.
    pub help: ProviderHelp,
    /// Where asking it for models stands, while it is being asked.
    pub listing: Option<Listing>,
    /** The models it listed last time it answered, even in an earlier run of
    Dendri, so a slow or failed answer never empties the list. */
    pub last_listed: Vec<ModelInfo>,
}

/// A provider tried from Settings > Providers before it is saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderTest {
    pub running: bool,
    /// What it found, in words for the page, or why it failed.
    pub result: Option<Result<String, String>>,
}

/// A step of asking for models, and when it began, for the seconds shown beside it.
#[derive(Debug, Clone, Copy)]
pub struct Listing {
    pub step: ListingStep,
    pub since: Instant,
}

impl ProviderEntry {
    /// The models to offer: the fresh list, or the last one while there is none.
    pub fn offered(&self) -> &[ModelInfo] {
        match &self.models {
            Models::Ready(models) => models,
            Models::Loading | Models::Failed(_) => &self.last_listed,
            Models::Unavailable => &[],
        }
    }
}

/// What every provider reported, kept for the model picker and settings.
#[derive(Debug, Default)]
pub struct ModelCatalog {
    pub generation: u64,
    pub entries: Vec<ProviderEntry>,
    /// Each provider's last report of its usage limits, by provider id. Kept across refreshes.
    pub usage: std::collections::BTreeMap<String, Reported>,
    /// Providers being asked for their usage limits now.
    pub checking: std::collections::BTreeSet<String>,
    /// Each provider's last model list, by provider id, kept in `cache_file`.
    last_listed: BTreeMap<String, Vec<ModelInfo>>,
    cache_file: Option<PathBuf>,
}

impl ModelCatalog {
    /// An empty catalog that keeps each provider's last model list in `file`.
    pub fn with_cache(file: PathBuf) -> Self {
        let last_listed = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            last_listed,
            cache_file: Some(file),
            ..Self::default()
        }
    }

    fn save_cache(&self) {
        let Some(file) = &self.cache_file else {
            return;
        };
        let written = serde_json::to_vec_pretty(&self.last_listed)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(file, bytes));
        if let Err(error) = written {
            tracing::warn!(%error, file = %file.display(), "could not keep the model lists");
        }
    }

    /** Whether a model program is still being asked for its models. Starting
    another program for it meanwhile, to warm it up or check its usage, slowed
    every one of them down on a slow PC. */
    pub fn programs_listing(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.help.is_program && entry.models == Models::Loading)
    }

    /// Where asking `provider` for its models stands now.
    pub fn set_listing(&mut self, generation: u64, provider: &str, step: ListingStep) {
        if generation != self.generation {
            return;
        }
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == provider) {
            entry.listing = Some(Listing {
                step,
                since: Instant::now(),
            });
        }
    }

    /// Starts a fresh catalog for the given providers, all loading.
    pub fn reset(
        &mut self,
        generation: u64,
        providers: impl Iterator<Item = (String, String, ProviderHelp)>,
    ) {
        self.generation = generation;
        self.entries = providers
            .map(|(id, name, help)| ProviderEntry {
                last_listed: self.last_listed.get(&id).cloned().unwrap_or_default(),
                id,
                name,
                status: None,
                models: Models::Loading,
                help,
                listing: None,
            })
            .collect();
    }

    pub fn set_status(&mut self, generation: u64, provider: &str, status: ProviderStatus) {
        if generation != self.generation {
            return;
        }
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == provider) {
            if matches!(status, ProviderStatus::Missing { .. }) {
                entry.models = Models::Unavailable;
                entry.listing = None;
            }
            entry.status = Some(status);
        }
    }

    /// A provider answered when asked for its usage limits, or could not be asked.
    pub fn usage_checked(
        &mut self,
        provider: &str,
        reading: Result<UsageReading, String>,
        at: SystemTime,
    ) {
        self.checking.remove(provider);
        self.usage
            .insert(provider.to_owned(), Reported { reading, at });
    }

    /** A limit that came with a reply joins the provider's last reading. The
    reading keeps its time, because its other limits are no newer. */
    pub fn usage_in_reply(&mut self, provider: &str, usage: Usage, at: SystemTime) {
        if let Some(Reported {
            reading: Ok(reading),
            ..
        }) = self.usage.get_mut(provider)
        {
            reading.update(usage);
            return;
        }
        self.usage.insert(
            provider.to_owned(),
            Reported {
                reading: Ok(UsageReading::single(usage)),
                at,
            },
        );
    }

    pub fn set_models(
        &mut self,
        generation: u64,
        provider: &str,
        result: Result<Vec<ModelInfo>, String>,
    ) {
        if generation != self.generation {
            return;
        }
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == provider) else {
            return;
        };
        entry.listing = None;
        entry.models = match result {
            Ok(models) => Models::Ready(models),
            Err(error) => Models::Failed(error),
        };
        if let Models::Ready(models) = &entry.models {
            if !models.is_empty() && self.last_listed.get(provider) != Some(models) {
                entry.last_listed = models.clone();
                self.last_listed.insert(provider.to_owned(), models.clone());
                self.save_cache();
            }
        }
    }

    /// The first model any provider listed, in provider order.
    pub fn first_model(&self) -> Option<crate::picker::Choice> {
        self.entries.iter().find_map(|entry| {
            entry.offered().first().map(|model| crate::picker::Choice {
                provider: entry.id.clone(),
                model: model.id.clone(),
            })
        })
    }
}

/// One tool call in the activity feed.
#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    Running,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The tool's name, such as `click`.
    pub tool: String,
    pub summary: String,
    /// The model's own words for why, when it gave them.
    pub intent: Option<String>,
    pub state: StepState,
    pub started: Instant,
}

impl Step {
    /// What the feed shows: Dendri's own words when it gave them, else what the tool does.
    pub fn label(&self) -> &str {
        self.intent.as_deref().unwrap_or(&self.summary)
    }
}

/// One bubble in the activity feed, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedItem {
    /// Something Dendri said.
    Said(String),
    Step(Step),
}

/// An action waiting for the user's yes or no.
pub struct PendingApproval {
    pub request: ApprovalRequest,
    reply: Option<oneshot::Sender<bool>>,
}

impl PendingApproval {
    pub fn answer(mut self, allowed: bool) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(allowed);
        }
    }
}

/// How the last run ended, which the mascot shows for a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Finished,
    Stopped,
    Failed,
}

/// Voice, as the prompt bar and the mascot show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum VoiceState {
    #[default]
    Off,
    /// The microphone is open for the wake phrase only.
    Waiting,
    /// Dendri is taking down what the user says.
    Listening {
        /// Started by the wake phrase, so a pause ends it instead of a key.
        hands_free: bool,
    },
    /// Listening ended and Dendri is making out the last words.
    Understanding {
        /// Started by the wake phrase, as `Listening` was.
        hands_free: bool,
    },
    /// Voice did not work; the bar offers the one fix.
    Problem(VoiceProblem),
}

impl VoiceState {
    /// Whether what the user says is being taken down right now.
    pub fn is_listening(&self) -> bool {
        matches!(self, Self::Listening { .. })
    }

    /// Whether the microphone is open at all, for the on-screen indicator.
    pub fn mic_open(&self) -> bool {
        matches!(self, Self::Waiting | Self::Listening { .. })
    }

    /// Whether listening ended and the last words are still being made out.
    pub fn is_understanding(&self) -> bool {
        matches!(self, Self::Understanding { .. })
    }
}

/// Most marks kept at once; older ones have long faded.
const MARK_BACKLOG: usize = 32;

/// Where a call landed on screen, and when Dendri said so.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownMark {
    pub mark: Mark,
    pub stage: MarkStage,
    pub at: Instant,
    /// Which tool call it belongs to, so the pointer layer can say when it gets there.
    pub call: u64,
}

/// The prompt, the run in progress and what it has said and done.
#[derive(Default)]
pub struct Conversation {
    pub draft: String,
    /// Selected text or files that go with the next request.
    pub attachments: Vec<Attachment>,
    pub cancel: Option<CancellationToken>,
    /// Everything Dendri said this run, for runs whose provider only returns the end.
    pub reply: String,
    /// What the program reported on the side, shown when a run ends with nothing.
    pub warnings: Vec<String>,
    pub feed: Vec<FeedItem>,
    pub error: Option<String>,
    /// The run's error in English, for Dendri's voice.
    pub error_aloud: Option<String>,
    pub approval: Option<PendingApproval>,
    pub outcome: Option<(Outcome, Instant)>,
    /// The last thing Dendri saw, and a count that changes with every new look.
    pub glimpse: Option<Glimpse>,
    pub glimpse_version: u64,
    /// Counts runs, so a new run's feed animates in fresh.
    pub run: u64,
    pub voice: VoiceState,
    /// How loud the microphone is right now, 0 to 1, while Dendri listens.
    pub mic_level: f32,
    /// Dendri is making out words it already heard while it keeps listening.
    pub mulling: bool,
    /// A warning that a usage limit is close (false) or reached (true), for this run.
    pub usage_notice: Option<(String, bool)>,
    /// The user is talking right now, as Dendri's own recognizer hears it.
    pub talking: bool,
    /** The microphone is open while Dendri works, only to catch a stop, a new
    request or an answer; Dendri shows it listening only while the user talks. */
    pub overhearing: bool,
    /// What Dendri pointed at this run, oldest first, for the pointer layer.
    pub marks: Vec<ShownMark>,
    /// What the user typed and sent while this run worked, oldest first.
    pub added: Vec<String>,
    /// A finished task Dendri offers to save as a workflow, until the user answers.
    pub workflow_offer: Option<crate::workflows::Workflow>,
    /// The run works on text the user selected, so its answer can be copied with a click.
    pub offers_copy: bool,
}

impl Conversation {
    pub fn is_running(&self) -> bool {
        self.cancel.is_some()
    }

    /// Clears the last run's output before a new one starts.
    pub fn begin(&mut self, cancel: CancellationToken) {
        self.reply.clear();
        self.warnings.clear();
        self.feed.clear();
        self.error = None;
        self.error_aloud = None;
        self.outcome = None;
        self.usage_notice = None;
        self.glimpse = None;
        self.marks.clear();
        self.added.clear();
        self.workflow_offer = None;
        self.offers_copy = false;
        self.run += 1;
        self.cancel = Some(cancel);
    }

    /// The steps in the feed, oldest first.
    pub fn steps(&self) -> impl DoubleEndedIterator<Item = &Step> {
        self.feed.iter().filter_map(|item| match item {
            FeedItem::Step(step) => Some(step),
            FeedItem::Said(_) => None,
        })
    }

    /// Whether a tool call is running right now.
    pub fn acting(&self) -> bool {
        self.steps()
            .next_back()
            .is_some_and(|step| step.state == StepState::Running)
    }

    /// Stops the run. Any open approval is declined so the tool call returns.
    pub fn stop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(approval) = self.approval.take() {
            approval.answer(false);
        }
    }

    pub fn ask(&mut self, request: ApprovalRequest, reply: oneshot::Sender<bool>) {
        // A second ask cannot arrive while one is open, as tool calls run one at a time.
        if let Some(previous) = self.approval.take() {
            previous.answer(false);
        }
        self.approval = Some(PendingApproval {
            request,
            reply: Some(reply),
        });
    }

    pub fn apply(&mut self, event: RunEvent) {
        match event {
            RunEvent::Text(text) => self.say(&text),
            // Notes about the run, such as which model answered, belong in the log, not the feed.
            RunEvent::Note(note) => tracing::info!(%note, "run note"),
            // The app keeps usage per provider; see `DendriApp::usage_in_reply`.
            RunEvent::Usage(_) => {}
            RunEvent::Warning(warning) => self.warnings.push(warning),
            RunEvent::ToolStarted {
                tool,
                summary,
                intent,
            } => self.feed.push(FeedItem::Step(Step {
                tool,
                summary,
                intent,
                state: StepState::Running,
                started: Instant::now(),
            })),
            RunEvent::ToolFinished { ok, detail } => {
                let running = self.feed.iter_mut().rev().find_map(|item| match item {
                    FeedItem::Step(step) if step.state == StepState::Running => Some(step),
                    _ => None,
                });
                if let Some(step) = running {
                    step.state = if ok {
                        StepState::Done
                    } else {
                        StepState::Failed(detail)
                    };
                }
            }
            RunEvent::Looked(glimpse) => {
                self.glimpse = Some(glimpse);
                self.glimpse_version += 1;
            }
            RunEvent::Mark { mark, stage, call } => {
                if self.marks.len() >= MARK_BACKLOG {
                    self.marks.remove(0);
                }
                self.marks.push(ShownMark {
                    mark,
                    stage,
                    at: Instant::now(),
                    call,
                });
            }
        }
    }

    /// Adds model text to the reply and to the feed, joining text that arrives in pieces.
    fn say(&mut self, text: &str) {
        self.reply.push_str(text);
        match self.feed.last_mut() {
            Some(FeedItem::Said(said)) => said.push_str(text),
            _ => self.feed.push(FeedItem::Said(text.to_owned())),
        }
    }

    /// Shows something Dendri did itself, without a run, in place of the last run's words.
    pub fn answer(&mut self, text: &str) {
        self.feed = vec![FeedItem::Said(text.to_owned())];
        text.clone_into(&mut self.reply);
        self.offers_copy = false;
        self.workflow_offer = None;
    }

    pub fn finish(&mut self, result: Result<String, RunProblem>) {
        let stopped = self
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        self.cancel = None;
        if let Some(approval) = self.approval.take() {
            approval.answer(false);
        }
        for item in &mut self.feed {
            if let FeedItem::Step(step) = item {
                if step.state == StepState::Running {
                    step.state = StepState::Failed("Stopped".into());
                }
            }
        }
        let outcome = match result {
            Ok(text) => {
                // Some providers stream nothing and only return the final answer.
                if self.reply.trim().is_empty() && !text.trim().is_empty() {
                    self.say(&text);
                }
                if self.feed.is_empty() {
                    // A run that said and did nothing failed somewhere; say where.
                    self.error = Some(self.silent_run_message());
                    Outcome::Failed
                } else {
                    Outcome::Finished
                }
            }
            Err(_) if stopped => Outcome::Stopped,
            Err(problem) => {
                self.error = Some(problem.shown);
                self.error_aloud = Some(problem.english);
                Outcome::Failed
            }
        };
        self.outcome = Some((outcome, Instant::now()));
    }

    /// Why a run ended without a word or an action, as far as the program said.
    fn silent_run_message(&self) -> String {
        let reason = self.warnings.join(" / ");
        if reason.is_empty() {
            "The model finished without replying or doing anything. Check that its CLI is signed in, or try another model in Settings > Models.".into()
        } else {
            tr!(
                "The model finished without replying. It reported: {}",
                reason
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            label: id.to_uppercase(),
            description: String::new(),
        }
    }

    #[test]
    fn the_first_ready_model_is_offered_in_provider_order() {
        let mut catalog = ModelCatalog::default();
        let providers =
            ["a", "b"].map(|id| (id.to_owned(), id.to_uppercase(), ProviderHelp::default()));
        catalog.reset(1, providers.into_iter());
        assert!(catalog.first_model().is_none());
        catalog.set_models(1, "b", Ok(vec![info("b-1")]));
        catalog.set_models(1, "a", Err("not signed in".into()));
        let choice = catalog.first_model().unwrap();
        assert_eq!(
            (choice.provider.as_str(), choice.model.as_str()),
            ("b", "b-1")
        );
    }
    #[test]
    fn stale_results_are_ignored() {
        let mut catalog = ModelCatalog::default();
        catalog.reset(
            2,
            [("a".to_owned(), "A".to_owned(), ProviderHelp::default())].into_iter(),
        );
        catalog.set_models(1, "a", Ok(vec![info("old")]));
        assert_eq!(catalog.entries[0].models, Models::Loading);
        catalog.set_models(2, "a", Ok(vec![info("new")]));
        assert_eq!(catalog.entries[0].models, Models::Ready(vec![info("new")]));
    }

    #[test]
    fn missing_provider_is_not_loading() {
        let mut catalog = ModelCatalog::default();
        catalog.reset(
            1,
            [("a".to_owned(), "A".to_owned(), ProviderHelp::default())].into_iter(),
        );
        catalog.set_status(
            1,
            "a",
            ProviderStatus::Missing {
                detail: "not installed".into(),
            },
        );
        assert_eq!(catalog.entries[0].models, Models::Unavailable);
    }

    #[test]
    fn tool_events_update_the_latest_running_step() {
        let mut conversation = Conversation::default();
        conversation.begin(CancellationToken::new());
        conversation.apply(RunEvent::ToolStarted {
            tool: "click".into(),
            summary: "Click".into(),
            intent: None,
        });
        conversation.apply(RunEvent::ToolFinished {
            ok: false,
            detail: "Declined".into(),
        });
        conversation.apply(RunEvent::ToolStarted {
            tool: "click".into(),
            summary: "Type".into(),
            intent: Some("Typing the name".into()),
        });
        let steps: Vec<&Step> = conversation.steps().collect();
        assert_eq!(steps[0].state, StepState::Failed("Declined".into()));
        assert_eq!(steps[1].state, StepState::Running);
        assert_eq!(steps[1].label(), "Typing the name");
        assert_eq!(steps[0].label(), "Click");
        assert!(conversation.acting());
    }

    #[test]
    fn stopping_marks_the_outcome_and_declines_open_approval() {
        let mut conversation = Conversation::default();
        let cancel = CancellationToken::new();
        conversation.begin(cancel.clone());
        let (reply, mut answer) = oneshot::channel();
        conversation.ask(
            ApprovalRequest {
                tool: "click".into(),
                summary: "Click".into(),
                spoken: "Click".into(),
            },
            reply,
        );
        conversation.stop();
        assert!(cancel.is_cancelled());
        assert_eq!(answer.try_recv(), Ok(false));
        conversation.finish(Err(RunProblem {
            shown: "cancelled".into(),
            english: "cancelled".into(),
        }));
        assert!(matches!(conversation.outcome, Some((Outcome::Stopped, _))));
        assert!(conversation.error.is_none());
        assert!(!conversation.is_running());
    }

    #[test]
    fn final_text_fills_an_empty_reply() {
        let mut conversation = Conversation::default();
        conversation.begin(CancellationToken::new());
        conversation.finish(Ok("All done".into()));
        assert_eq!(conversation.reply, "All done");
        assert_eq!(conversation.feed, vec![FeedItem::Said("All done".into())]);
    }

    #[test]
    fn a_silent_run_is_an_error_that_carries_what_the_program_said() {
        let mut conversation = Conversation::default();
        conversation.begin(CancellationToken::new());
        conversation.finish(Ok(String::new()));
        assert!(matches!(conversation.outcome, Some((Outcome::Failed, _))));
        assert!(conversation.error.as_deref().unwrap().contains("signed in"));
        conversation.begin(CancellationToken::new());
        conversation.apply(RunEvent::Warning("agy: tool click was denied".into()));
        conversation.finish(Ok(String::new()));
        assert!(conversation
            .error
            .as_deref()
            .unwrap()
            .contains("click was denied"));
    }

    #[test]
    fn streamed_text_joins_until_a_step_breaks_it() {
        let mut conversation = Conversation::default();
        conversation.begin(CancellationToken::new());
        conversation.apply(RunEvent::Text("Opening ".into()));
        conversation.apply(RunEvent::Text("Notepad".into()));
        conversation.apply(RunEvent::ToolStarted {
            tool: "click".into(),
            summary: "Click".into(),
            intent: None,
        });
        conversation.apply(RunEvent::Text("Done".into()));
        assert_eq!(conversation.feed.len(), 3);
        assert_eq!(
            conversation.feed[0],
            FeedItem::Said("Opening Notepad".into())
        );
        assert_eq!(conversation.feed[2], FeedItem::Said("Done".into()));
        conversation.finish(Ok("ignored because text streamed".into()));
        assert_eq!(conversation.feed.len(), 3);
        assert!(!conversation.acting());
    }

    #[test]
    fn a_new_look_replaces_the_glimpse_and_bumps_its_version() {
        let mut conversation = Conversation::default();
        let glimpse = Glimpse {
            width: 1,
            height: 1,
            rgba: std::sync::Arc::from(vec![0_u8; 4]),
        };
        conversation.apply(RunEvent::Looked(glimpse.clone()));
        conversation.apply(RunEvent::Looked(glimpse));
        assert_eq!(conversation.glimpse_version, 2);
        conversation.begin(CancellationToken::new());
        assert!(conversation.glimpse.is_none());
    }
}
