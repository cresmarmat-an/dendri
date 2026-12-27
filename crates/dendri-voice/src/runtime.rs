//! ONNX Runtime, loaded once from the voice folder and shared by speaking and hearing.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock, RwLockReadGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use ort::environment::Environment;
use ort::ep::CPU;
use ort::session::Session;

use crate::config::VoiceConfig;
use crate::VoiceError;

/// ONNX Runtime can be loaded once per process.
static RUNTIME: OnceLock<Result<Environment, String>> = OnceLock::new();

/** Held for reading by every model load and run, and taken for writing by
`close`, which waits for the work in flight. */
static WORK: RwLock<()> = RwLock::new(());
/// Set by `close`; no model work starts after it.
static CLOSED: AtomicBool = AtomicBool::new(false);
/// ONNX Runtime's setting that treats packed weights as plain ones.
const UNPACK_ON_LOAD: &str = "session.disable_quant_qdq";
/// How often `close` looks whether the work in flight is done.
const CLOSE_POLL: Duration = Duration::from_millis(10);

/** Marks a model load or run as in progress until the guard is dropped, or
fails once `close` has been called. Callers take it once, at the outermost
load or run, never while already holding it. */
pub(crate) fn working() -> Result<RwLockReadGuard<'static, ()>, VoiceError> {
    let guard = WORK.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    if CLOSED.load(Ordering::SeqCst) {
        return Err(VoiceError::Closed);
    }
    Ok(guard)
}

/** Stops new speaking and hearing work and waits up to `wait` for the work in
flight to finish. Call it before the process exits: ONNX Runtime tears itself
down as the process ends, and a thread still loading or running a model at that
moment crashes the process. True when nothing was left running. */
pub fn close(wait: Duration) -> bool {
    CLOSED.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + wait;
    loop {
        match WORK.try_write() {
            Ok(_) | Err(TryLockError::Poisoned(_)) => return true,
            Err(TryLockError::WouldBlock) if Instant::now() >= deadline => return false,
            Err(TryLockError::WouldBlock) => thread::sleep(CLOSE_POLL),
        }
    }
}

/// What a model is for, which decides how it uses memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Runs now and then, so the memory a sentence took is given back after it.
    Speaking,
    /// Runs many small steps for each word heard, so it keeps its memory between them.
    Hearing,
}

/** Opens the model at `model` with the shared runtime, which is loaded from
the voice folder `dir` the first time. */
pub fn open(
    config: &VoiceConfig,
    dir: &Path,
    model: &Path,
    purpose: Purpose,
) -> Result<Session, VoiceError> {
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
        // Unpacks weights stored in 8 bits once, as the model loads, not again for every sentence.
        .with_config_entry(UNPACK_ON_LOAD, "1")
        .map_err(|error| VoiceError::Model(error.to_string()))?
        .with_execution_providers([CPU::default()
            .with_arena_allocator(purpose == Purpose::Hearing)
            .build()])
        .map_err(|error| VoiceError::Model(error.to_string()))?
        .commit_from_file(model)?)
}

/// All but one of the processor's threads: answers come fast, and the app keeps one to draw with.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(1).max(1))
}
