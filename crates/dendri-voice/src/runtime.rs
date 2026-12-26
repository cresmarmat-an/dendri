//! ONNX Runtime, loaded once from the voice folder and shared by speaking and hearing.

use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;

use crate::config::VoiceConfig;
use crate::VoiceError;

/// ONNX Runtime can be loaded once per process.
static RUNTIME: OnceLock<Result<Environment, String>> = OnceLock::new();

/** Opens the model at `model` with the shared runtime, which is loaded from
the voice folder `dir` the first time. */
pub fn open(config: &VoiceConfig, dir: &Path, model: &Path) -> Result<Session, VoiceError> {
    let environment = RUNTIME
        .get_or_init(|| {
            let library = dir.join(&config.runtime().library);
            ort::init_from(&library)
                .map_err(|error| error.to_string())?
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| VoiceError::Model(error.clone()))?;
    /* Without spinning, the worker threads sleep as soon as a sentence or a
    stretch of speech is done instead of busy-waiting for more, which kept
    processor cores awake between pieces. */
    Ok(Session::builder(environment)?
        .with_intra_threads(threads())
        .map_err(|error| VoiceError::Model(error.to_string()))?
        .with_intra_op_spinning(false)
        .map_err(|error| VoiceError::Model(error.to_string()))?
        .commit_from_file(model)?)
}

/// All but one of the processor's threads: answers come fast, and the app keeps one to draw with.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(1).max(1))
}
