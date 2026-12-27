// One request on its way to a run: what the model gets, and what the user sees of it.

use crate::activity::Source;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// The request with what came with it: files, selected text or a workflow's steps.
    pub prompt: String,
    /// The request as the user put it, for the conversation and the history.
    pub asked: String,
    pub source: Source,
}
