use std::sync::mpsc;

use async_trait::async_trait;
use dendri_agent::{
    AgentError, Approval, ApprovalRequest, ModelInfo, ProviderStatus, RunEvent, SummaryJob,
    UsageReading,
};
use dendri_core::i18n::{in_language, ENGLISH};
use dendri_desktop::selection::{NoSelection, Selection};
use dendri_desktop::speech::{Heard, VoiceProblem};
use tokio::sync::oneshot;

use crate::alerts::AlertAnswer;

/// Where asking one provider for its models stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingStep {
    /// Waiting for another program to finish starting, so they do not start at once.
    Queued,
    /// Asking now; `attempt` counts from 1.
    Asking { attempt: u32 },
}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunProblem {
    /// What to show, in the language in use.
    pub shown: String,
    /// The same in English, for Dendri's voice and the log.
    pub english: String,
}

impl From<AgentError> for RunProblem {
    fn from(error: AgentError) -> Self {
        Self {
            shown: error.to_string(),
            english: in_language(ENGLISH, || error.to_string()),
        }
    }
}

/// Everything background work reports to the UI thread.
pub enum UiEvent {
    /// The larger recognizer finished downloading, failed or was cancelled.
    HearingChanged,
    Status {
        generation: u64,
        provider: String,
        status: ProviderStatus,
    },
    Models {
        generation: u64,
        provider: String,
        result: Result<Vec<ModelInfo>, String>,
    },
    /// Where asking a provider for its models stands, for the progress line in Settings.
    Listing {
        generation: u64,
        provider: String,
        step: ListingStep,
    },
    /// What trying a provider from Settings > Providers found, in words, or why it failed.
    ProviderTested(Result<String, String>),
    /// A provider's usage limits as it reported them when asked, or why it could not be asked.
    Usage {
        provider: String,
        result: Result<UsageReading, String>,
    },
    Run(RunEvent),
    RunFinished(Result<String, RunProblem>),
    /// The user moved their own mouse during the run with this number.
    MouseMoved {
        run: u64,
    },
    /// The model's summary of older conversation, asked for in the background, or why it failed.
    Summarized {
        job: SummaryJob,
        result: Result<String, String>,
    },
    Approval {
        request: ApprovalRequest,
        reply: oneshot::Sender<bool>,
    },
    /// A global shortcut went down or came back up.
    Hotkey {
        id: u32,
        pressed: bool,
    },
    /// The user pressed something on one of Dendri's notifications.
    AlertAnswered(AlertAnswer),
    /// The text selected in the app in use, or why there is none.
    Selected(Result<Selection, NoSelection>),
    /// Esc went down twice in quick succession while a run was going.
    EscapeTwice,
    /// Voice from one listening session, numbered so a late word from an old one is ignored.
    Heard {
        session: u64,
        heard: Heard,
    },
    /// The wake watch heard its phrase, or stopped with a problem; numbered like `Heard`.
    Woke {
        watch: u64,
        result: Result<(), VoiceProblem>,
    },
}

/// Sends events to the UI and wakes it so they are handled at once.
#[derive(Clone)]
pub struct Notifier {
    sender: mpsc::Sender<UiEvent>,
    ctx: egui::Context,
}

impl Notifier {
    pub fn new(ctx: egui::Context) -> (Self, mpsc::Receiver<UiEvent>) {
        let (sender, receiver) = mpsc::channel();
        (Self { sender, ctx }, receiver)
    }

    pub fn send(&self, event: UiEvent) {
        // The receiver only goes away when the app is closing.
        if self.sender.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

/// Asks the user through the prompt bar's approval card.
pub struct UiApproval {
    notifier: Notifier,
}

impl UiApproval {
    pub fn new(notifier: Notifier) -> Self {
        Self { notifier }
    }
}

#[async_trait]
impl Approval for UiApproval {
    async fn approve(&self, request: ApprovalRequest) -> bool {
        let (reply, answer) = oneshot::channel();
        self.notifier.send(UiEvent::Approval { request, reply });
        // A dropped card, such as the app closing, counts as a no.
        answer.await.unwrap_or(false)
    }
}
