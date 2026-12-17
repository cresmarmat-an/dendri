use std::time::Instant;

use axon_agent::{ApprovalRequest, ModelInfo, ProviderStatus, RunEvent};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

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
}

/// What every provider reported, kept for the model picker and settings.
#[derive(Debug, Default)]
pub struct ModelCatalog {
    pub generation: u64,
    pub entries: Vec<ProviderEntry>,
}

impl ModelCatalog {
    /// Starts a fresh catalog for the given providers, all loading.
    pub fn reset(&mut self, generation: u64, providers: impl Iterator<Item = (String, String)>) {
        self.generation = generation;
        self.entries = providers
            .map(|(id, name)| ProviderEntry {
                id,
                name,
                status: None,
                models: Models::Loading,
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
            }
            entry.status = Some(status);
        }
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
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == provider) {
            entry.models = match result {
                Ok(models) => Models::Ready(models),
                Err(error) => Models::Failed(error),
            };
        }
    }

    /// The label of a model, if its provider listed it.
    pub fn model_label(&self, provider: &str, model: &str) -> Option<String> {
        let entry = self.entries.iter().find(|entry| entry.id == provider)?;
        match &entry.models {
            Models::Ready(models) => models
                .iter()
                .find(|info| info.id == model)
                .map(|info| info.label.clone()),
            _ => None,
        }
    }
}

/// One tool call in the activity list.
#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    Running,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub summary: String,
    pub state: StepState,
    pub started: Instant,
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

/// The prompt, the run in progress and what it has said and done.
#[derive(Default)]
pub struct Conversation {
    pub draft: String,
    pub cancel: Option<CancellationToken>,
    pub reply: String,
    pub notes: Vec<String>,
    pub steps: Vec<Step>,
    pub error: Option<String>,
    pub approval: Option<PendingApproval>,
    pub outcome: Option<(Outcome, Instant)>,
}

impl Conversation {
    pub fn is_running(&self) -> bool {
        self.cancel.is_some()
    }

    /// Clears the last run's output before a new one starts.
    pub fn begin(&mut self, cancel: CancellationToken) {
        self.reply.clear();
        self.notes.clear();
        self.steps.clear();
        self.error = None;
        self.outcome = None;
        self.cancel = Some(cancel);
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
            RunEvent::Text(text) => self.reply.push_str(&text),
            RunEvent::Note(note) => self.notes.push(note),
            RunEvent::ToolStarted(summary) => self.steps.push(Step {
                summary,
                state: StepState::Running,
                started: Instant::now(),
            }),
            RunEvent::ToolFinished { ok, detail } => {
                if let Some(step) = self
                    .steps
                    .iter_mut()
                    .rev()
                    .find(|step| step.state == StepState::Running)
                {
                    step.state = if ok {
                        StepState::Done
                    } else {
                        StepState::Failed(detail)
                    };
                }
            }
        }
    }

    pub fn finish(&mut self, result: Result<String, String>) {
        let stopped = self
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        self.cancel = None;
        if let Some(approval) = self.approval.take() {
            approval.answer(false);
        }
        for step in &mut self.steps {
            if step.state == StepState::Running {
                step.state = StepState::Failed("Stopped".into());
            }
        }
        let outcome = match result {
            Ok(text) => {
                // Some providers stream nothing and only return the final answer.
                if self.reply.trim().is_empty() {
                    self.reply = text;
                }
                Outcome::Finished
            }
            Err(_) if stopped => Outcome::Stopped,
            Err(error) => {
                self.error = Some(error);
                Outcome::Failed
            }
        };
        self.outcome = Some((outcome, Instant::now()));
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
    fn stale_results_are_ignored() {
        let mut catalog = ModelCatalog::default();
        catalog.reset(2, [("a".to_owned(), "A".to_owned())].into_iter());
        catalog.set_models(1, "a", Ok(vec![info("old")]));
        assert_eq!(catalog.entries[0].models, Models::Loading);
        catalog.set_models(2, "a", Ok(vec![info("new")]));
        assert_eq!(catalog.model_label("a", "new").as_deref(), Some("NEW"));
    }

    #[test]
    fn missing_provider_is_not_loading() {
        let mut catalog = ModelCatalog::default();
        catalog.reset(1, [("a".to_owned(), "A".to_owned())].into_iter());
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
        conversation.apply(RunEvent::ToolStarted("Click".into()));
        conversation.apply(RunEvent::ToolFinished {
            ok: false,
            detail: "Declined".into(),
        });
        conversation.apply(RunEvent::ToolStarted("Type".into()));
        assert_eq!(
            conversation.steps[0].state,
            StepState::Failed("Declined".into())
        );
        assert_eq!(conversation.steps[1].state, StepState::Running);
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
            },
            reply,
        );
        conversation.stop();
        assert!(cancel.is_cancelled());
        assert_eq!(answer.try_recv(), Ok(false));
        conversation.finish(Err("cancelled".into()));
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
    }
}
