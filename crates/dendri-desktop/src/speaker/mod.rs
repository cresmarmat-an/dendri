/*!
    Dendri's spoken voice. This is the one place that turns text into speech, so a
    different engine only has to replace what is behind `Speaker` and `voices`.

    On Windows Dendri speaks with its own offline voice (`dendri_voice`) when the
    voice files are installed beside the app, and with the voices that ship with
    Windows otherwise, or when the user picks one of those. Other systems have
    no voice yet: `voices` is empty and `Speaker` stays silent.

    A `Speaker` owns two threads. The maker turns queued lines into sound ahead
    of time, a sentence at a time (`pieces`), and keeps short ones for the next
    time (`kept`). The player pushes made sentences into one continuous stream to
    the speakers (`playback`), so they follow each other with no gap. It starts as
    soon as the sound made so far lasts until the next line is done, judged by
    how fast recent lines were made (`pace`). `stop` drops the queue and silences Dendri at once, so the
    user can cut it off by talking or pressing Esc twice.
*/

// Only Windows speaks so far; elsewhere these are only tested.
#[cfg_attr(not(windows), allow(dead_code))]
mod kept;
#[cfg_attr(not(windows), allow(dead_code))]
mod pace;
#[cfg_attr(not(windows), allow(dead_code))]
mod pieces;
#[cfg_attr(not(windows), allow(dead_code))]
mod queue;
#[cfg_attr(not(windows), allow(dead_code))]
mod wav;

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "silent.rs")]
mod imp;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use dendri_voice::VoiceConfig;

/// The heading Windows' voices are listed under.
#[cfg_attr(not(windows), allow(dead_code))]
const SYSTEM_GROUP: &str = "From Windows";
/// Ids of Dendri's own voices start with this.
pub const BUILT_IN_PREFIX: &str = "dendri:";

/// One installed voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceInfo {
    /// Stable id to store in settings.
    pub id: String,
    /// Name to show, such as "Microsoft Aria".
    pub name: String,
    /// The heading it is listed under, such as "British women", in English.
    pub group: String,
    /// How it sounds in a word or two, in English, or a Windows voice's language.
    pub about: String,
}

impl VoiceInfo {
    /// Whether this is one of Dendri's own voices rather than a Windows one.
    pub fn built_in(&self) -> bool {
        self.id.starts_with(BUILT_IN_PREFIX)
    }
}

/// How lines are spoken.
#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    /** Voice id from `voices`; empty uses Dendri's own voice when it is
    installed and the system default otherwise. */
    pub voice: String,
    /// 1.0 is normal speed; Windows voices accept 0.5 to 6.0, Dendri's own 0.5 to 2.0.
    pub rate: f64,
    /// 0.0 is silent, 1.0 is full volume.
    pub volume: f64,
}

impl Default for Delivery {
    fn default() -> Self {
        Self {
            voice: String::new(),
            rate: 1.0,
            volume: 1.0,
        }
    }
}

/// Slowest and fastest speaking rate the engine accepts.
pub const RATE_RANGE: std::ops::RangeInclusive<f64> = 0.5..=6.0;

impl Delivery {
    /// The same delivery with rate and volume inside what the engine accepts.
    fn clamped(&self) -> Self {
        Self {
            voice: self.voice.trim().to_owned(),
            rate: clamp_or(self.rate, *RATE_RANGE.start(), *RATE_RANGE.end(), 1.0),
            volume: clamp_or(self.volume, 0.0, 1.0, 1.0),
        }
    }
}

fn clamp_or(value: f64, low: f64, high: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        fallback
    }
}

/// What the player thread is told.
enum Signal {
    #[cfg_attr(not(windows), allow(dead_code))]
    Say(String, Delivery),
    Stop,
    /// A reply's first words arrived then; the time until they are heard goes in the log.
    #[cfg_attr(not(windows), allow(dead_code))]
    TimeFrom(Instant),
    /// Load the voice this delivery uses, ahead of its first line.
    #[cfg_attr(not(windows), allow(dead_code))]
    Prepare(Delivery),
    /// The maker finished a line, or could not make it.
    #[cfg_attr(not(windows), allow(dead_code))]
    Made {
        line: u64,
        sound: Option<Sound>,
    },
}

/// One made line: mono samples, -1 to 1, and how long making them took, nothing for a kept one.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
struct Sound {
    samples: Vec<f32>,
    rate: u32,
    making: Duration,
}

impl Sound {
    fn secs(&self) -> f32 {
        self.samples.len() as f32 / self.rate.max(1) as f32
    }
}

/// Speaks lines on its own threads until dropped.
pub struct Speaker {
    signals: mpsc::Sender<Signal>,
    state: Arc<SpeakingState>,
}

/// What the player thread reports back to the `Speaker`.
#[derive(Default)]
struct SpeakingState {
    /// A line is playing or waiting to.
    busy: AtomicBool,
    /// Sound is coming out right now, which is what the mascot's mouth follows.
    audible: AtomicBool,
}

impl SpeakingState {
    fn quiet(&self) {
        self.busy.store(false, Ordering::Relaxed);
        self.audible.store(false, Ordering::Relaxed);
    }
}

impl Speaker {
    /// Starts the speaking threads. If they cannot start, every call is a quiet no-op.
    pub fn start() -> Self {
        let (signals, received) = mpsc::channel();
        let state = Arc::new(SpeakingState::default());
        let thread_state = Arc::clone(&state);
        let back = signals.clone();
        let spawned = thread::Builder::new()
            .name("dendri-speaker".into())
            .spawn(move || {
                if let Err(error) = imp::play_lines(&received, back, &thread_state) {
                    tracing::warn!(%error, "Dendri's voice is off");
                }
                thread_state.quiet();
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start Dendri's voice");
        }
        Self { signals, state }
    }

    /// Queues a line after anything already queued.
    pub fn say(&self, line: &str, delivery: &Delivery) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        // The thread only goes away if speech could not start, which was logged.
        let _ = self
            .signals
            .send(Signal::Say(line.to_owned(), delivery.clamped()));
    }

    /** Loads the voice `delivery` uses in the background, so the first line
    spoken with it starts without waiting for the voice to load. */
    pub fn prepare(&self, delivery: &Delivery) {
        let _ = self.signals.send(Signal::Prepare(delivery.clamped()));
    }

    /// Logs how long after `since`, when a reply's first words arrived, it is first heard.
    pub fn time_first_sound(&self, since: Instant) {
        let _ = self.signals.send(Signal::TimeFrom(since));
    }

    /// Silences the current line and drops the queue.
    pub fn stop(&self) {
        self.state.quiet();
        let _ = self.signals.send(Signal::Stop);
    }

    /// True while a line is playing or waiting to.
    pub fn is_speaking(&self) -> bool {
        self.state.busy.load(Ordering::Relaxed)
    }

    /// True only while sound is playing, which is what the mascot's mouth follows.
    pub fn is_audible(&self) -> bool {
        self.state.audible.load(Ordering::Relaxed)
    }
}

/// Whether a delivery asks for Dendri's own voice rather than a Windows one.
#[cfg_attr(not(windows), allow(dead_code))]
fn wants_own(delivery: &Delivery) -> bool {
    delivery.voice.is_empty() || delivery.voice.starts_with(BUILT_IN_PREFIX)
}

/// Every voice that comes with Dendri, its default first, whether its files are here or not.
pub fn own_voices() -> Vec<VoiceInfo> {
    let config = match VoiceConfig::built_in() {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(%error, "Dendri's voices cannot be listed");
            return Vec::new();
        }
    };
    config
        .voices
        .into_iter()
        .map(|voice| VoiceInfo {
            id: voice.id,
            name: voice.name,
            group: voice.group,
            about: voice.about,
        })
        .collect()
}

/** Dendri's own voices when their files are installed beside the app, then the
voices that ship with Windows: the system default first, then by language and
name. Asked on a thread of its own, so the caller's thread is never set up for
the speech engine. Slow enough that callers should keep the answer. */
pub fn voices() -> Vec<VoiceInfo> {
    let asked = thread::Builder::new()
        .name("dendri-voices".into())
        .spawn(|| imp::voices().map_err(|error| error.to_string()));
    let answer = match asked {
        Ok(handle) => handle
            .join()
            .unwrap_or_else(|_| Err("the voice list thread stopped".to_owned())),
        Err(error) => Err(error.to_string()),
    };
    answer.unwrap_or_else(|error| {
        tracing::warn!(%error, "could not list the installed voices");
        Vec::new()
    })
}

/// A sound of `samples` equal samples.
#[cfg(test)]
fn sound_for_tests(samples: usize, rate: u32, making_ms: u64) -> Sound {
    Sound {
        samples: vec![0.1; samples],
        rate,
        making: Duration::from_millis(making_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivery_is_kept_inside_what_the_engine_accepts() {
        let wild = Delivery {
            voice: "  some-voice ".into(),
            rate: 40.0,
            volume: f64::NAN,
        };
        let clamped = wild.clamped();
        assert_eq!(clamped.voice, "some-voice");
        assert_eq!(clamped.rate, *RATE_RANGE.end());
        assert_eq!(clamped.volume, 1.0);
        let slow = Delivery {
            rate: 0.0,
            volume: -1.0,
            ..Delivery::default()
        };
        assert_eq!(slow.clamped().rate, *RATE_RANGE.start());
        assert_eq!(slow.clamped().volume, 0.0);
    }

    #[test]
    fn a_speaker_takes_lines_and_stops_without_blocking() {
        let speaker = Speaker::start();
        speaker.say("   ", &Delivery::default());
        speaker.say("Testing.", &Delivery::default());
        speaker.stop();
        assert!(!speaker.is_speaking());
        assert!(!speaker.is_audible());
    }

    #[test]
    fn built_in_voices_are_told_apart() {
        let own = VoiceInfo {
            id: format!("{BUILT_IN_PREFIX}young"),
            name: "Dendri".into(),
            group: "Dendri's own".into(),
            about: "Young".into(),
        };
        assert!(own.built_in());
        let system = VoiceInfo {
            id: "HKEY_LOCAL_MACHINE\\voice".into(),
            ..own
        };
        assert!(!system.built_in());
    }

    /** On Windows, every listed Windows voice can turn a short line into audio. CI
    images may have no voices, in which case there is nothing to check. */
    #[cfg(windows)]
    #[test]
    fn installed_voices_can_speak() {
        use windows::core::HSTRING;
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;

        let found: Vec<VoiceInfo> = voices()
            .into_iter()
            .filter(|voice| !voice.built_in())
            .collect();
        for voice in &found {
            assert!(!voice.id.is_empty());
            assert!(!voice.name.is_empty());
        }
        if found.is_empty() {
            return;
        }
        let synthesizer = SpeechSynthesizer::new().expect("the synthesizer starts");
        let stream = synthesizer
            .SynthesizeTextToStreamAsync(&HSTRING::from("Ready when you are."))
            .and_then(|operation| operation.get())
            .expect("a line becomes audio");
        assert!(stream.Size().expect("the stream has a size") > 0);
    }
}
