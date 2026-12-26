/*!
    Dictation and the wake phrase. Both use Dendri's own offline recognizer
    (Whisper, from `dendri_voice`) when its files are installed beside the app, and
    the speech recognizer that ships with Windows otherwise, or when the user picks
    it. Other systems report that voice is not available yet.

    A `Listener` runs on its own thread from `start` until `finish`, or until the
    user has been quiet for its silence limit, reporting words as they are
    recognized and everything said once it stops.

    A `WakeWatch` listens for a short wake phrase only, so the user can start
    talking to Dendri without a shortcut. With Dendri's own recognizer it writes
    down the start of each stretch of speech and compares it with the phrase,
    allowing for small slips such as "Dendry"; Windows' recognizer matches the
    phrase against a fixed list. Every check is logged, so a phrase that is
    never heard shows why.
*/

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dendri_voice::hearing::{self, Recognizer as Whisper};
use dendri_voice::VoiceConfig;
use serde::{Deserialize, Serialize};

use crate::mic::{Recording, RecordingError};
use crate::stretches::{StretchRules, Stretches};

/// Which recognizer turns dictation into words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recognizer {
    /// Dendri's own offline recognizer, falling back to Windows' when it is not installed.
    #[default]
    Dendri,
    Windows,
}

/** Dendri's recognizer, loaded once and kept, since loading takes a moment,
with the choice it was loaded for. */
static WHISPER: Mutex<Option<Loaded>> = Mutex::new(None);
/// The folder of the larger recognizer the user downloaded, while it should be used.
static LARGER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// When Dendri's recognizer was last asked for, so it can be let go after a quiet spell.
static LAST_ASKED: Mutex<Option<Instant>> = Mutex::new(None);

/// The recognizer that is loaded and the larger recognizer's folder it came from, if any.
struct Loaded {
    whisper: Whisper,
    larger: Option<PathBuf>,
}
/// How long the listener waits for sound before checking whether to stop.
const SOUND_WAIT: Duration = Duration::from_millis(50);
/// Seconds at the start of each stretch of speech checked for the wake phrase.
const WAKE_CLIP_SECS: f32 = 2.5;
/// The language the wake phrase is written down in, so it comes out in letters the phrase uses.
const WAKE_LANGUAGE: &str = "en";
/// One slip is allowed for every this many letters of the wake phrase.
const WAKE_SLIP_EVERY: usize = 4;
/// The phrase may start this many words into what was heard, after an "um" or "okay".
const WAKE_START_WORDS: usize = 3;
/// Most characters of a wake check written to the log.
const WAKE_LOG_CHARS: usize = 60;

/// What the listener heard, sent from its own thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// Words so far; later ones may still change.
    Partial(String),
    /// Everything said so far, after a pause; these words will not change.
    Settled(String),
    /** Dendri's own recognizer started (true) or finished (false) making out a
    stretch of speech while it keeps listening. */
    Busy(bool),
    /// Dendri's own recognizer hears the user start (true) or stop (false) talking.
    Talking(bool),
    /// Everything said, once listening stops.
    Final(String),
    /// Listening could not start or ended early.
    Failed(VoiceProblem),
}

/// Why voice did not work, with the one place the user can fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceProblem {
    /// Windows' online speech recognition setting is off.
    SpeechSettingOff,
    /// No microphone, or the microphone is blocked for desktop apps.
    MicrophoneBlocked,
    /// The system language has no dictation support.
    LanguageUnsupported,
    /// This system has no speech recognizer Dendri can use yet.
    Unsupported,
    /// The microphone stayed silent the whole time Dendri listened.
    NoSound {
        microphone: String,
    },
    /// There was sound, but no words were made out; `windows` when Windows' recognizer listened.
    NoWords {
        windows: bool,
    },
    Other(String),
}

impl VoiceProblem {
    /// One sentence for the user.
    pub fn message(&self) -> String {
        match self {
            Self::SpeechSettingOff => {
                "Voice needs Windows' online speech recognition turned on.".to_owned()
            }
            Self::MicrophoneBlocked => {
                "Dendri can't hear a microphone. Check that one is plugged in and that desktop apps may use it.".to_owned()
            }
            Self::LanguageUnsupported => {
                "Windows has no dictation for your display language yet.".to_owned()
            }
            Self::Unsupported => "Voice works on Windows for now.".to_owned(),
            Self::NoSound { microphone } => format!(
                "Dendri heard no sound from {microphone}. Check that it isn't muted and that it's the microphone Windows records from."
            ),
            Self::NoWords { windows: true } => {
                "Dendri heard you, but Windows made out no words. Check that Windows' speech language matches the language you speak.".to_owned()
            }
            Self::NoWords { windows: false } => {
                "Dendri heard you but couldn't make out the words. Try again a little closer to the microphone.".to_owned()
            }
            Self::Other(detail) => format!("Voice stopped: {detail}"),
        }
    }

    /// The system settings page that fixes this, if there is one.
    pub fn settings_page(&self) -> Option<&'static str> {
        match self {
            Self::SpeechSettingOff => Some("ms-settings:privacy-speech"),
            Self::MicrophoneBlocked => Some("ms-settings:privacy-microphone"),
            Self::LanguageUnsupported => Some("ms-settings:regionlanguage"),
            Self::NoSound { .. } => Some("ms-settings:sound"),
            Self::NoWords { windows: true } => Some("ms-settings:speech"),
            Self::NoWords { windows: false } => Some("ms-settings:sound"),
            Self::Unsupported | Self::Other(_) => None,
        }
    }
}

/// Receives what the listener hears. Called from the listener's thread.
pub type HeardSink = Arc<dyn Fn(Heard) + Send + Sync>;

/// One listening session.
pub struct Listener {
    stop: Option<mpsc::Sender<()>>,
}

impl Listener {
    /** Starts listening until `finish`, or until the user has been quiet for
    `silence_limit`. Before the first words Dendri's own recognizer waits at
    least `first_words`, so a session opened for a reply gives the user time to
    start; Windows' recognizer uses `silence_limit` throughout. Problems arrive
    through `sink` as `Heard::Failed`. */
    pub fn start(
        sink: HeardSink,
        silence_limit: Duration,
        first_words: Duration,
        recognizer: Recognizer,
    ) -> Self {
        let (stop, stopped) = mpsc::channel();
        let thread_sink = Arc::clone(&sink);
        let ended = stop.clone();
        let spawned = thread::Builder::new()
            .name("dendri-voice".into())
            .spawn(move || {
                let own = match recognizer {
                    Recognizer::Dendri => {
                        listen_own(&thread_sink, &stopped, silence_limit, first_words)
                    }
                    Recognizer::Windows => Own::Unavailable,
                };
                let result = match own {
                    Own::Heard(result) => result,
                    Own::Unavailable => {
                        tracing::info!("listening with Windows speech recognition");
                        imp::listen(&thread_sink, &stopped, ended, silence_limit)
                    }
                };
                let heard = match result {
                    Ok(text) => Heard::Final(text),
                    Err(problem) => Heard::Failed(problem),
                };
                thread_sink(heard);
            });
        if let Err(error) = spawned {
            sink(Heard::Failed(VoiceProblem::Other(error.to_string())));
        }
        Self { stop: Some(stop) }
    }

    /// Stops listening; the full text arrives as `Heard::Final`.
    pub fn finish(mut self) {
        self.request_stop();
    }

    fn request_stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The thread may have ended already, which is fine.
            let _ = stop.send(());
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.request_stop();
    }
}

/// How listening with Dendri's own recognizer went.
enum Own {
    Heard(Result<String, VoiceProblem>),
    /// Its files are missing or it could not load; Windows' recognizer listens instead.
    Unavailable,
}

/// Whether Dendri's own recognizer is installed beside the app.
pub fn dendri_can_hear() -> bool {
    VoiceConfig::built_in().is_ok_and(|config| hearing::hearing_dir(&config).is_some())
}

/** Loads Dendri's recognizer in the background, so the first time the user
talks is not held up by loading it. Does nothing when it is not installed. */
pub fn prepare_hearing() {
    let spawned = thread::Builder::new()
        .name("dendri-hearing-load".into())
        .spawn(|| {
            if let Ok(mut slot) = WHISPER.lock() {
                load_whisper(&mut slot);
            }
        });
    if let Err(error) = spawned {
        tracing::debug!(%error, "could not load Dendri's hearing ahead of time");
    }
}

/** Lets Dendri's recognizer go once nobody has asked for it for `quiet`,
freeing the memory it holds: about 200 MB for Whisper base and much more for
the larger model. It loads again the next time it is needed, which takes a
moment. Returns true when it was let go. A recognizer in use is kept. */
pub fn release_hearing_after(quiet: Duration) -> bool {
    let idle = LAST_ASKED
        .lock()
        .ok()
        .and_then(|asked| *asked)
        .is_some_and(|asked| asked.elapsed() >= quiet);
    if !idle {
        return false;
    }
    // A listener holds the lock while it hears, so a busy recognizer is never dropped.
    let Ok(mut slot) = WHISPER.try_lock() else {
        return false;
    };
    let released = slot.take().is_some();
    if released {
        tracing::info!("let Dendri's hearing go after a quiet spell");
    }
    released
}

/** Has Dendri's own recognizer use the larger model in `dir`, or Whisper base
with `None`. The change applies the next time it listens. */
pub fn use_larger_hearing(dir: Option<PathBuf>) {
    match LARGER.lock() {
        Ok(mut larger) => *larger = dir,
        Err(error) => tracing::warn!(%error, "could not change Dendri's hearing"),
    }
}

/** Fills `slot` with the recognizer if it is empty or was loaded for another
choice; false when it cannot load. A larger model that fails to load falls
back to Whisper base. */
fn load_whisper(slot: &mut Option<Loaded>) -> bool {
    if let Ok(mut asked) = LAST_ASKED.lock() {
        *asked = Some(Instant::now());
    }
    let larger = LARGER.lock().ok().and_then(|larger| larger.clone());
    if slot.as_ref().is_some_and(|loaded| loaded.larger == larger) {
        return true;
    }
    *slot = None;
    let loaded = match &larger {
        Some(dir) => Whisper::load_larger(dir).or_else(|error| {
            tracing::warn!(%error, "the larger recognizer did not load; using Whisper base");
            Whisper::load()
        }),
        None => Whisper::load(),
    };
    match loaded {
        Ok(whisper) => {
            *slot = Some(Loaded { whisper, larger });
            true
        }
        Err(error) => {
            tracing::info!(%error, "Dendri's own hearing is unavailable");
            false
        }
    }
}

/** Records the microphone and hands each stretch of speech to Dendri's own
recognizer as the user pauses, reporting the words so far after each one. */
fn listen_own(
    sink: &HeardSink,
    stop: &mpsc::Receiver<()>,
    silence_limit: Duration,
    first_words: Duration,
) -> Own {
    let Ok(config) = VoiceConfig::built_in() else {
        return Own::Unavailable;
    };
    if hearing::hearing_dir(&config).is_none() {
        return Own::Unavailable;
    }
    let (sound, recorded) = mpsc::channel::<Vec<f32>>();
    let recording = match Recording::start(Box::new(move |samples| {
        // The listener may have stopped already, which is fine.
        let _ = sound.send(samples.to_vec());
    })) {
        Ok(recording) => recording,
        Err(error) => {
            tracing::warn!(%error, "could not record from the microphone");
            return Own::Heard(Err(match error {
                RecordingError::NoMicrophone | RecordingError::Blocked => {
                    VoiceProblem::MicrophoneBlocked
                }
                RecordingError::Other(detail) => VoiceProblem::Other(detail),
            }));
        }
    };
    let Ok(mut slot) = WHISPER.lock() else {
        return Own::Unavailable;
    };
    if !load_whisper(&mut slot) {
        return Own::Unavailable;
    }
    let Some(Loaded { whisper, .. }) = slot.as_mut() else {
        return Own::Unavailable;
    };
    tracing::info!("listening with Dendri's own recognizer");
    let rules = stretch_rules(whisper.config());
    let mut stretches = Stretches::new(rules);
    let mut phrases: Vec<String> = Vec::new();
    // Until the first words, the wait counts from a point far enough ahead to last `first_words`.
    let mut last_sound = Instant::now() + first_words.saturating_sub(silence_limit);
    let mut talking = false;
    loop {
        if stop.try_recv().is_ok() {
            break;
        }
        match recorded.recv_timeout(SOUND_WAIT) {
            Ok(samples) => {
                for stretch in stretches.push(&samples) {
                    last_sound = Instant::now();
                    sink(Heard::Busy(true));
                    let heard = understand(whisper, &stretch, &mut phrases);
                    sink(Heard::Busy(false));
                    if heard {
                        sink(Heard::Settled(join(&phrases, None)));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if stretches.talking() != talking {
            talking = stretches.talking();
            sink(Heard::Talking(talking));
        }
        // Quiet for the silence limit, counted from the last speech, ends listening.
        if stretches.talking() {
            last_sound = Instant::now();
        } else if last_sound.elapsed() >= silence_limit {
            break;
        }
    }
    drop(recording);
    while let Ok(samples) = recorded.try_recv() {
        for stretch in stretches.push(&samples) {
            understand(whisper, &stretch, &mut phrases);
        }
    }
    if let Some(stretch) = stretches.finish() {
        understand(whisper, &stretch, &mut phrases);
    }
    Own::Heard(Ok(join(&phrases, None)))
}

/// Understands one stretch and keeps its words; true when it held any.
fn understand(whisper: &mut Whisper, stretch: &[f32], phrases: &mut Vec<String>) -> bool {
    let seconds = stretch.len() as f32 / hearing::SAMPLE_RATE as f32;
    let started = Instant::now();
    match whisper.understand(stretch) {
        Ok(understood) => {
            tracing::info!(
                language = %understood.language,
                seconds,
                elapsed_ms = started.elapsed().as_millis(),
                characters = understood.text.chars().count(),
                "understood a stretch of speech"
            );
            if understood.text.is_empty() {
                return false;
            }
            phrases.push(understood.text);
            true
        }
        Err(error) => {
            tracing::warn!(%error, seconds, "could not understand a stretch of speech");
            false
        }
    }
}

fn stretch_rules(hearing: &dendri_voice::Hearing) -> StretchRules {
    StretchRules {
        sample_rate: hearing::SAMPLE_RATE,
        quiet_level: hearing.quiet_level,
        speech_over_background: hearing.speech_over_background,
        shortest_speech: hearing.shortest_speech,
        phrase_pause: hearing.phrase_pause,
        lead_in: hearing.lead_in,
        longest_stretch: hearing.longest_stretch,
    }
}

/// Called from the watch's thread when the wake phrase is heard, or with why it stopped.
pub type WakeSink = Arc<dyn Fn(Result<(), VoiceProblem>) + Send + Sync>;

/// What ends one wait of the wake watch's thread.
#[cfg_attr(not(windows), allow(dead_code))]
enum WakeSignal {
    /// The watch was dropped.
    Stop,
    /// Windows ended the session; `None` when it may simply start again.
    Ended(Option<VoiceProblem>),
}

/// Listens for a wake phrase until dropped.
pub struct WakeWatch {
    stop: Option<mpsc::Sender<WakeSignal>>,
}

impl WakeWatch {
    /** Starts listening for any of `phrases` with `recognizer`. Each match calls
    `sink` with `Ok`; a problem calls it with `Err` and ends the watch. */
    pub fn start(phrases: Vec<String>, sink: WakeSink, recognizer: Recognizer) -> Self {
        let (stop, signals) = mpsc::channel();
        let thread_sink = Arc::clone(&sink);
        let ended = stop.clone();
        let spawned = thread::Builder::new()
            .name("dendri-wake".into())
            .spawn(move || {
                let own = match recognizer {
                    Recognizer::Dendri => wake_own(&phrases, &thread_sink, &signals),
                    Recognizer::Windows => Own::Unavailable,
                };
                let result = match own {
                    Own::Heard(result) => result.map(drop),
                    Own::Unavailable => {
                        tracing::info!(phrases = ?phrases, "waiting for the wake phrase with Windows speech recognition");
                        imp::wake(&phrases, &thread_sink, &signals, ended)
                    }
                };
                if let Err(problem) = result {
                    tracing::warn!(problem = %problem.message(), "the wake phrase watch stopped");
                    thread_sink(Err(problem));
                }
            });
        if let Err(error) = spawned {
            sink(Err(VoiceProblem::Other(error.to_string())));
        }
        Self { stop: Some(stop) }
    }
}

impl Drop for WakeWatch {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The thread may have ended already, which is fine.
            let _ = stop.send(WakeSignal::Stop);
        }
    }
}

/** Waits for the wake phrase with Dendri's own recognizer until the watch is
dropped: the start of each stretch of speech is written down in English and
compared with `phrases`. */
fn wake_own(phrases: &[String], sink: &WakeSink, signals: &mpsc::Receiver<WakeSignal>) -> Own {
    let Ok(config) = VoiceConfig::built_in() else {
        return Own::Unavailable;
    };
    if hearing::hearing_dir(&config).is_none() {
        return Own::Unavailable;
    }
    let loaded = WHISPER.lock().is_ok_and(|mut slot| load_whisper(&mut slot));
    if !loaded {
        return Own::Unavailable;
    }
    let (sound, recorded) = mpsc::channel::<Vec<f32>>();
    let recording = match Recording::start(Box::new(move |samples| {
        // The watch may have stopped already, which is fine.
        let _ = sound.send(samples.to_vec());
    })) {
        Ok(recording) => recording,
        Err(error) => {
            tracing::warn!(%error, "the wake phrase watch could not record from the microphone");
            return Own::Heard(Err(match error {
                RecordingError::NoMicrophone | RecordingError::Blocked => {
                    VoiceProblem::MicrophoneBlocked
                }
                RecordingError::Other(detail) => VoiceProblem::Other(detail),
            }));
        }
    };
    tracing::info!(phrases = ?phrases, "waiting for the wake phrase with Dendri's own recognizer");
    let mut stretches = Stretches::new(stretch_rules(&config.hearing));
    loop {
        match signals.try_recv() {
            Ok(WakeSignal::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
            Ok(WakeSignal::Ended(_)) | Err(mpsc::TryRecvError::Empty) => {}
        }
        match recorded.recv_timeout(SOUND_WAIT) {
            Ok(samples) => {
                for stretch in stretches.push(&samples) {
                    if check_wake(&stretch, phrases) {
                        sink(Ok(()));
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(recording);
    tracing::info!("stopped waiting for the wake phrase");
    Own::Heard(Ok(String::new()))
}

/// Writes down the start of one stretch of speech and says whether it begins with a wake phrase.
fn check_wake(stretch: &[f32], phrases: &[String]) -> bool {
    let clip = (WAKE_CLIP_SECS * hearing::SAMPLE_RATE as f32) as usize;
    let start = &stretch[..stretch.len().min(clip)];
    let Ok(mut slot) = WHISPER.lock() else {
        return false;
    };
    let Some(Loaded { whisper, .. }) = slot.as_mut() else {
        return false;
    };
    let started = Instant::now();
    let heard = match whisper.understand_in(start, Some(WAKE_LANGUAGE)) {
        Ok(understood) => understood.text,
        Err(error) => {
            tracing::warn!(%error, "could not check a stretch of speech for the wake phrase");
            return false;
        }
    };
    let matched = phrases
        .iter()
        .any(|phrase| says_wake_phrase(&heard, phrase));
    tracing::info!(
        heard = %heard.chars().take(WAKE_LOG_CHARS).collect::<String>(),
        matched,
        seconds = start.len() as f32 / hearing::SAMPLE_RATE as f32,
        elapsed_ms = started.elapsed().as_millis(),
        "checked for the wake phrase"
    );
    matched
}

/** Whether `heard` says `phrase` near its start, allowing small slips in
spelling and spacing, such as "Hey, Dendry!" for "Hey Dendri". */
pub fn says_wake_phrase(heard: &str, phrase: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let wanted: String = words(phrase).concat();
    let count = words(phrase).len();
    if wanted.is_empty() {
        return false;
    }
    let heard = words(heard);
    let allowed = (wanted.chars().count() / WAKE_SLIP_EVERY).max(1);
    let starts = heard.len().min(WAKE_START_WORDS);
    (0..starts).any(|start| {
        (count.saturating_sub(1).max(1)..=count + 1).any(|length| {
            let end = (start + length).min(heard.len());
            let joined: String = heard[start..end].concat();
            edits(&joined, &wanted) <= allowed
        })
    })
}

/// How many single-letter changes turn `a` into `b`.
fn edits(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &left) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &right) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(left != right));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Joins recognized phrases with single spaces.
fn join(phrases: &[String], tail: Option<&str>) -> String {
    phrases
        .iter()
        .map(String::as_str)
        .chain(tail)
        .map(str::trim)
        .filter(|phrase| !phrase.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
mod imp {
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::{Duration, Instant};

    use windows::core::{Interface, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::SpeechRecognition::{
        ISpeechRecognitionConstraint, SpeechContinuousRecognitionCompletedEventArgs,
        SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession,
        SpeechRecognitionConfidence, SpeechRecognitionHypothesisGeneratedEventArgs,
        SpeechRecognitionListConstraint, SpeechRecognitionResultStatus, SpeechRecognitionScenario,
        SpeechRecognitionTopicConstraint, SpeechRecognizer,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    use windows_collections::IIterable;

    use super::{join, Heard, HeardSink, VoiceProblem, WakeSignal, WakeSink};

    /// Windows' error when online speech recognition is turned off in privacy settings.
    const SPEECH_PRIVACY_DECLINED: u32 = 0x8004_5509;
    /// Access denied, which the recognizer returns when the microphone is blocked.
    const ACCESS_DENIED: u32 = 0x8007_0005;
    /// TimeSpan counts 100 nanosecond ticks.
    const TICKS_PER_SEC: i64 = 10_000_000;
    /// The wake watch restarts its session after this much silence, so it never times out.
    const WAKE_SESSION_SECS: u64 = 600;
    /// A wake session that ends sooner than this counts as a failed start.
    const WAKE_QUICK_END: Duration = Duration::from_secs(2);
    /// This many failed starts in a row end the watch with a problem.
    const WAKE_QUICK_ENDS_ALLOWED: u32 = 3;

    struct Shared {
        phrases: Vec<String>,
        problem: Option<VoiceProblem>,
    }

    pub fn listen(
        sink: &HeardSink,
        stop: &mpsc::Receiver<()>,
        ended: mpsc::Sender<()>,
        silence_limit: Duration,
    ) -> Result<String, VoiceProblem> {
        start_thread();
        let recognizer = SpeechRecognizer::new().map_err(problem)?;
        let result = run(&recognizer, sink, stop, ended, silence_limit);
        close(&recognizer);
        result
    }

    pub fn wake(
        phrases: &[String],
        sink: &WakeSink,
        signals: &mpsc::Receiver<WakeSignal>,
        ended: mpsc::Sender<WakeSignal>,
    ) -> Result<(), VoiceProblem> {
        start_thread();
        let recognizer = SpeechRecognizer::new().map_err(problem)?;
        let result = watch_wake(&recognizer, phrases, sink, signals, ended);
        close(&recognizer);
        result
    }

    fn start_thread() {
        // SAFETY: called once at the start of a thread that owns no other COM state.
        if let Err(error) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            tracing::debug!(%error, "the voice thread was already initialized");
        }
    }

    fn close(recognizer: &SpeechRecognizer) {
        if let Err(error) = recognizer.Close() {
            tracing::debug!(%error, "could not close the speech recognizer");
        }
    }

    fn add_constraint(
        recognizer: &SpeechRecognizer,
        constraint: &ISpeechRecognitionConstraint,
    ) -> Result<(), VoiceProblem> {
        recognizer
            .Constraints()
            .and_then(|constraints| constraints.Append(constraint))
            .map_err(problem)?;
        let compiled = recognizer
            .CompileConstraintsAsync()
            .and_then(|operation| operation.get())
            .map_err(problem)?;
        let status = compiled.Status().map_err(problem)?;
        if status == SpeechRecognitionResultStatus::Success {
            Ok(())
        } else {
            Err(from_status(status))
        }
    }

    fn set_silence_limit(session: &SpeechContinuousRecognitionSession, limit: Duration) {
        let ticks = i64::try_from(limit.as_secs())
            .unwrap_or(i64::MAX / TICKS_PER_SEC)
            .saturating_mul(TICKS_PER_SEC);
        let silence = TimeSpan { Duration: ticks };
        if let Err(error) = session.SetAutoStopSilenceTimeout(silence) {
            tracing::debug!(%error, "could not set the silence limit");
        }
    }

    fn run(
        recognizer: &SpeechRecognizer,
        sink: &HeardSink,
        stop: &mpsc::Receiver<()>,
        ended: mpsc::Sender<()>,
        silence_limit: Duration,
    ) -> Result<String, VoiceProblem> {
        let topic = SpeechRecognitionTopicConstraint::Create(
            SpeechRecognitionScenario::Dictation,
            &HSTRING::from("dictation"),
        )
        .map_err(problem)?;
        add_constraint(
            recognizer,
            &topic
                .cast::<ISpeechRecognitionConstraint>()
                .map_err(problem)?,
        )?;

        let shared = Arc::new(Mutex::new(Shared {
            phrases: Vec::new(),
            problem: None,
        }));
        watch_hypotheses(recognizer, sink, &shared)?;
        let session = recognizer.ContinuousRecognitionSession().map_err(problem)?;
        set_silence_limit(&session, silence_limit);
        watch_results(&session, sink, &shared, ended)?;
        session
            .StartAsync()
            .and_then(|action| action.get())
            .map_err(problem)?;

        // A stop request, the listener being dropped or the session ending on its own ends the wait.
        let _ = stop.recv();
        if let Err(error) = session.StopAsync().and_then(|action| action.get()) {
            // The session may have ended by itself, such as after long silence.
            tracing::debug!(%error, "the voice session had already stopped");
        }
        let shared = shared
            .lock()
            .map_err(|_| VoiceProblem::Other("the voice thread stopped".into()))?;
        match &shared.problem {
            Some(problem) if shared.phrases.is_empty() => Err(problem.clone()),
            _ => Ok(join(&shared.phrases, None)),
        }
    }

    fn watch_hypotheses(
        recognizer: &SpeechRecognizer,
        sink: &HeardSink,
        shared: &Arc<Mutex<Shared>>,
    ) -> Result<(), VoiceProblem> {
        let sink = Arc::clone(sink);
        let shared = Arc::clone(shared);
        let handler = TypedEventHandler::<
            SpeechRecognizer,
            SpeechRecognitionHypothesisGeneratedEventArgs,
        >::new(move |_, args| {
            let text = args.ok()?.Hypothesis()?.Text()?.to_string_lossy();
            if let Ok(shared) = shared.lock() {
                sink(Heard::Partial(join(&shared.phrases, Some(&text))));
            }
            Ok(())
        });
        recognizer
            .HypothesisGenerated(&handler)
            .map(|_| ())
            .map_err(problem)
    }

    fn watch_results(
        session: &SpeechContinuousRecognitionSession,
        sink: &HeardSink,
        shared: &Arc<Mutex<Shared>>,
        ended: mpsc::Sender<()>,
    ) -> Result<(), VoiceProblem> {
        let result_sink = Arc::clone(sink);
        let result_shared = Arc::clone(shared);
        let results = TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionResultGeneratedEventArgs,
        >::new(move |_, args| {
            let result = args.ok()?.Result()?;
            if result.Status()? != SpeechRecognitionResultStatus::Success {
                return Ok(());
            }
            let text = result.Text()?.to_string_lossy();
            if let Ok(mut shared) = result_shared.lock() {
                shared.phrases.push(text);
                result_sink(Heard::Settled(join(&shared.phrases, None)));
            }
            Ok(())
        });
        session.ResultGenerated(&results).map_err(problem)?;

        let done_shared = Arc::clone(shared);
        let completed = TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionCompletedEventArgs,
        >::new(move |_, args| {
            let status = args.ok()?.Status()?;
            if !ended_cleanly(status) {
                if let Ok(mut shared) = done_shared.lock() {
                    shared.problem = Some(from_status(status));
                }
            }
            // The listener may already be finishing, which is fine.
            let _ = ended.send(());
            Ok(())
        });
        session.Completed(&completed).map(|_| ()).map_err(problem)
    }

    fn ended_cleanly(status: SpeechRecognitionResultStatus) -> bool {
        [
            SpeechRecognitionResultStatus::Success,
            SpeechRecognitionResultStatus::UserCanceled,
            SpeechRecognitionResultStatus::TimeoutExceeded,
        ]
        .contains(&status)
    }

    fn watch_wake(
        recognizer: &SpeechRecognizer,
        phrases: &[String],
        sink: &WakeSink,
        signals: &mpsc::Receiver<WakeSignal>,
        ended: mpsc::Sender<WakeSignal>,
    ) -> Result<(), VoiceProblem> {
        let commands: IIterable<HSTRING> =
            phrases.iter().map(HSTRING::from).collect::<Vec<_>>().into();
        let list = SpeechRecognitionListConstraint::Create(&commands).map_err(problem)?;
        add_constraint(
            recognizer,
            &list
                .cast::<ISpeechRecognitionConstraint>()
                .map_err(problem)?,
        )?;
        let session = recognizer.ContinuousRecognitionSession().map_err(problem)?;
        set_silence_limit(&session, Duration::from_secs(WAKE_SESSION_SECS));
        watch_wake_results(&session, sink, ended)?;

        let mut quick_ends = 0;
        loop {
            let started = Instant::now();
            session
                .StartAsync()
                .and_then(|action| action.get())
                .map_err(problem)?;
            match signals.recv() {
                Ok(WakeSignal::Ended(None)) => {}
                Ok(WakeSignal::Ended(Some(problem))) => return Err(problem),
                Ok(WakeSignal::Stop) | Err(_) => {
                    if let Err(error) = session.StopAsync().and_then(|action| action.get()) {
                        tracing::debug!(%error, "the wake session had already stopped");
                    }
                    return Ok(());
                }
            }
            quick_ends = if started.elapsed() < WAKE_QUICK_END {
                quick_ends + 1
            } else {
                0
            };
            if quick_ends >= WAKE_QUICK_ENDS_ALLOWED {
                return Err(VoiceProblem::Other(
                    "Windows kept stopping the wake phrase listener".into(),
                ));
            }
        }
    }

    fn watch_wake_results(
        session: &SpeechContinuousRecognitionSession,
        sink: &WakeSink,
        ended: mpsc::Sender<WakeSignal>,
    ) -> Result<(), VoiceProblem> {
        let result_sink = Arc::clone(sink);
        let results = TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionResultGeneratedEventArgs,
        >::new(move |_, args| {
            let result = args.ok()?.Result()?;
            let sure = [
                SpeechRecognitionConfidence::High,
                SpeechRecognitionConfidence::Medium,
            ];
            if result.Status()? == SpeechRecognitionResultStatus::Success
                && sure.contains(&result.Confidence()?)
            {
                result_sink(Ok(()));
            }
            Ok(())
        });
        session.ResultGenerated(&results).map_err(problem)?;

        let completed = TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionCompletedEventArgs,
        >::new(move |_, args| {
            let status = args.ok()?.Status()?;
            let problem = (!ended_cleanly(status)).then(|| from_status(status));
            // The watch may already be stopping, which is fine.
            let _ = ended.send(WakeSignal::Ended(problem));
            Ok(())
        });
        session.Completed(&completed).map(|_| ()).map_err(problem)
    }

    fn from_status(status: SpeechRecognitionResultStatus) -> VoiceProblem {
        match status {
            SpeechRecognitionResultStatus::MicrophoneUnavailable => VoiceProblem::MicrophoneBlocked,
            SpeechRecognitionResultStatus::TopicLanguageNotSupported
            | SpeechRecognitionResultStatus::GrammarLanguageMismatch => {
                VoiceProblem::LanguageUnsupported
            }
            SpeechRecognitionResultStatus::NetworkFailure => {
                VoiceProblem::Other("speech recognition needs an internet connection".into())
            }
            other => VoiceProblem::Other(format!("speech recognition status {}", other.0)),
        }
    }

    fn problem(error: windows::core::Error) -> VoiceProblem {
        // HRESULT codes are compared as their unsigned bit pattern.
        match error.code().0 as u32 {
            SPEECH_PRIVACY_DECLINED => VoiceProblem::SpeechSettingOff,
            ACCESS_DENIED => VoiceProblem::MicrophoneBlocked,
            _ => VoiceProblem::Other(error.message()),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{HeardSink, VoiceProblem, WakeSignal, WakeSink};

    pub fn listen(
        _sink: &HeardSink,
        _stop: &mpsc::Receiver<()>,
        _ended: mpsc::Sender<()>,
        _silence_limit: Duration,
    ) -> Result<String, VoiceProblem> {
        Err(VoiceProblem::Unsupported)
    }

    pub fn wake(
        _phrases: &[String],
        _sink: &WakeSink,
        _signals: &mpsc::Receiver<WakeSignal>,
        _ended: mpsc::Sender<WakeSignal>,
    ) -> Result<(), VoiceProblem> {
        Err(VoiceProblem::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wake_phrase_is_heard_through_small_slips() {
        for heard in [
            "Hey Dendri.",
            "Hey, Dendry!",
            "hey dendree",
            "Hey Den Dri, open Chrome.",
            "Okay, hey Dendri",
            "Hay Dendri",
        ] {
            assert!(says_wake_phrase(heard, "Hey Dendri"), "{heard:?}");
        }
        for heard in [
            "Hey Denver.",
            "Hey, Andrea!",
            "The weather is nice today, hey Dendri",
            "",
        ] {
            assert!(!says_wake_phrase(heard, "Hey Dendri"), "{heard:?}");
        }
        assert!(!says_wake_phrase("anything", "  "));
        assert!(says_wake_phrase("Dendri!", "Dendri"));
    }

    #[test]
    fn edits_count_single_letter_changes() {
        assert_eq!(edits("dendri", "dendri"), 0);
        assert_eq!(edits("dendry", "dendri"), 1);
        assert_eq!(edits("", "abc"), 3);
        assert_eq!(edits("kitten", "sitting"), 3);
    }

    #[test]
    fn phrases_join_with_single_spaces() {
        let phrases = vec!["open notepad ".to_owned(), String::new()];
        assert_eq!(
            join(&phrases, Some(" and type hi")),
            "open notepad and type hi"
        );
        assert_eq!(join(&[], None), "");
    }

    #[test]
    fn fixable_problems_point_to_their_settings_page() {
        assert!(VoiceProblem::SpeechSettingOff.settings_page().is_some());
        assert!(VoiceProblem::MicrophoneBlocked.settings_page().is_some());
        assert!(VoiceProblem::Unsupported.settings_page().is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_report_unsupported() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sink: HeardSink = Arc::new(move |heard| {
            let _ = sender.send(heard);
        });
        let listener = Listener::start(
            sink,
            Duration::from_secs(2),
            Duration::ZERO,
            Recognizer::Windows,
        );
        listener.finish();
        let heard = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the listener reports");
        assert_eq!(heard, Heard::Failed(VoiceProblem::Unsupported));
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_have_no_wake_phrase() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sink: WakeSink = Arc::new(move |result| {
            let _ = sender.send(result);
        });
        let watch = WakeWatch::start(vec!["Hey Dendri".into()], sink, Recognizer::Windows);
        let result = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the watch reports");
        assert_eq!(result, Err(VoiceProblem::Unsupported));
        drop(watch);
    }
}
