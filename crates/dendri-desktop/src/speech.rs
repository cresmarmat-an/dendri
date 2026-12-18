/*!
    Push-to-talk dictation. On Windows it uses the speech recognizer that ships
    with Windows, so there is no key, no account and no model to download. Other
    systems report that voice is not available yet.

    A `Listener` runs on its own thread from `start` until `finish`, reporting
    words as they are recognized and everything said once it stops.
*/

use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

/// What the listener heard, sent from its own thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// Words so far; later ones may still change.
    Partial(String),
    /// Everything said so far, after a pause; these words will not change.
    Settled(String),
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
            Self::Other(detail) => format!("Voice stopped: {detail}"),
        }
    }

    /// The system settings page that fixes this, if there is one.
    pub fn settings_page(&self) -> Option<&'static str> {
        match self {
            Self::SpeechSettingOff => Some("ms-settings:privacy-speech"),
            Self::MicrophoneBlocked => Some("ms-settings:privacy-microphone"),
            Self::LanguageUnsupported => Some("ms-settings:regionlanguage"),
            Self::Unsupported | Self::Other(_) => None,
        }
    }
}

/// Receives what the listener hears. Called from the listener's thread.
pub type HeardSink = Arc<dyn Fn(Heard) + Send + Sync>;

/// One push-to-talk session.
pub struct Listener {
    stop: Option<mpsc::Sender<()>>,
}

impl Listener {
    /// Starts listening. Problems arrive through `sink` as `Heard::Failed`.
    pub fn start(sink: HeardSink) -> Self {
        let (stop, stopped) = mpsc::channel();
        let thread_sink = Arc::clone(&sink);
        let spawned = thread::Builder::new()
            .name("dendri-voice".into())
            .spawn(move || {
                let heard = match imp::listen(&thread_sink, &stopped) {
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

/// Joins recognized phrases with single spaces. Only Windows recognizes speech so far.
#[cfg_attr(not(windows), allow(dead_code))]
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

    use windows::core::{Interface, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::SpeechRecognition::{
        ISpeechRecognitionConstraint, SpeechContinuousRecognitionCompletedEventArgs,
        SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession,
        SpeechRecognitionHypothesisGeneratedEventArgs, SpeechRecognitionResultStatus,
        SpeechRecognitionScenario, SpeechRecognitionTopicConstraint, SpeechRecognizer,
    };
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    use super::{join, Heard, HeardSink, VoiceProblem};

    /// Windows' error when online speech recognition is turned off in privacy settings.
    const SPEECH_PRIVACY_DECLINED: u32 = 0x8004_5509;
    /// Access denied, which the recognizer returns when the microphone is blocked.
    const ACCESS_DENIED: u32 = 0x8007_0005;
    /// Silence this long ends a session on its own; long enough that holding the key decides.
    const SILENCE_LIMIT_SECS: i64 = 60;
    /// TimeSpan counts 100 nanosecond ticks.
    const TICKS_PER_SEC: i64 = 10_000_000;

    struct Shared {
        phrases: Vec<String>,
        problem: Option<VoiceProblem>,
    }

    pub fn listen(sink: &HeardSink, stop: &mpsc::Receiver<()>) -> Result<String, VoiceProblem> {
        // SAFETY: called once at the start of this thread, which owns no other COM state.
        if let Err(error) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            tracing::debug!(%error, "the voice thread was already initialized");
        }
        let recognizer = SpeechRecognizer::new().map_err(problem)?;
        let result = run(&recognizer, sink, stop);
        if let Err(error) = recognizer.Close() {
            tracing::debug!(%error, "could not close the speech recognizer");
        }
        result
    }

    fn run(
        recognizer: &SpeechRecognizer,
        sink: &HeardSink,
        stop: &mpsc::Receiver<()>,
    ) -> Result<String, VoiceProblem> {
        let topic = SpeechRecognitionTopicConstraint::Create(
            SpeechRecognitionScenario::Dictation,
            &HSTRING::from("dictation"),
        )
        .map_err(problem)?;
        recognizer
            .Constraints()
            .and_then(|constraints| {
                constraints.Append(&topic.cast::<ISpeechRecognitionConstraint>()?)
            })
            .map_err(problem)?;
        let compiled = recognizer
            .CompileConstraintsAsync()
            .and_then(|operation| operation.get())
            .map_err(problem)?;
        let status = compiled.Status().map_err(problem)?;
        if status != SpeechRecognitionResultStatus::Success {
            return Err(from_status(status));
        }

        let shared = Arc::new(Mutex::new(Shared {
            phrases: Vec::new(),
            problem: None,
        }));
        watch_hypotheses(recognizer, sink, &shared)?;
        let session = recognizer.ContinuousRecognitionSession().map_err(problem)?;
        let silence = TimeSpan {
            Duration: SILENCE_LIMIT_SECS * TICKS_PER_SEC,
        };
        if let Err(error) = session.SetAutoStopSilenceTimeout(silence) {
            tracing::debug!(%error, "could not lengthen the silence limit");
        }
        watch_results(&session, sink, &shared)?;
        session
            .StartAsync()
            .and_then(|action| action.get())
            .map_err(problem)?;

        // Either a stop request or the listener being dropped ends the wait.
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
            let fine = [
                SpeechRecognitionResultStatus::Success,
                SpeechRecognitionResultStatus::UserCanceled,
                SpeechRecognitionResultStatus::TimeoutExceeded,
            ];
            if !fine.contains(&status) {
                if let Ok(mut shared) = done_shared.lock() {
                    shared.problem = Some(from_status(status));
                }
            }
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

    use super::{HeardSink, VoiceProblem};

    pub fn listen(_sink: &HeardSink, _stop: &mpsc::Receiver<()>) -> Result<String, VoiceProblem> {
        Err(VoiceProblem::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let listener = Listener::start(sink);
        listener.finish();
        let heard = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the listener reports");
        assert_eq!(heard, Heard::Failed(VoiceProblem::Unsupported));
    }
}
