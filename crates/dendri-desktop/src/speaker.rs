/*!
    Dendri's spoken voice. This is the one place that turns text into speech, so a
    different engine only has to replace what is behind `Speaker` and `voices`.

    On Windows it uses the voices that ship with Windows, so it works with no key,
    account or download. Other systems have no voice yet: `voices` is empty and
    `Speaker` stays silent.

    A `Speaker` owns a thread that speaks queued lines in order. `stop` drops the
    queue and silences the current line at once, so the user can cut Dendri off
    by talking or pressing Esc twice.
*/

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

/// One installed voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceInfo {
    /// Stable id to store in settings.
    pub id: String,
    /// Name to show, such as "Microsoft Aria".
    pub name: String,
    /// Language tag, such as "en-US".
    pub language: String,
}

/// How lines are spoken.
#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    /// Voice id from `voices`; empty or unknown uses the system default.
    pub voice: String,
    /// 1.0 is normal speed; the engine accepts 0.5 to 6.0.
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

/// What the speaking thread is asked to do.
enum Signal {
    #[cfg_attr(not(windows), allow(dead_code))]
    Say(String, Delivery),
    Stop,
    /// The current line finished playing.
    #[cfg_attr(not(windows), allow(dead_code))]
    Ended,
}

/// Speaks lines on its own thread until dropped.
pub struct Speaker {
    signals: mpsc::Sender<Signal>,
    speaking: Arc<AtomicBool>,
}

impl Speaker {
    /// Starts the speaking thread. If it cannot start, every call is a quiet no-op.
    pub fn start() -> Self {
        let (signals, received) = mpsc::channel();
        let speaking = Arc::new(AtomicBool::new(false));
        let thread_speaking = Arc::clone(&speaking);
        let ended = signals.clone();
        let spawned = thread::Builder::new()
            .name("dendri-speaker".into())
            .spawn(move || {
                if let Err(error) = imp::speak_lines(&received, ended, &thread_speaking) {
                    tracing::warn!(%error, "Dendri's voice is off");
                }
                thread_speaking.store(false, Ordering::Relaxed);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start Dendri's voice");
        }
        Self { signals, speaking }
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

    /// Silences the current line and drops the queue.
    pub fn stop(&self) {
        self.speaking.store(false, Ordering::Relaxed);
        let _ = self.signals.send(Signal::Stop);
    }

    /// True while a line is playing or waiting to.
    pub fn is_speaking(&self) -> bool {
        self.speaking.load(Ordering::Relaxed)
    }
}

/// Lines waiting to be spoken, in order. Only Windows speaks so far.
#[cfg_attr(not(windows), allow(dead_code))]
struct Queue {
    lines: VecDeque<(String, Delivery)>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Queue {
    fn new() -> Self {
        Self {
            lines: VecDeque::new(),
        }
    }

    /// Applies a signal; returns false when it asks to stop the current line.
    fn take(&mut self, signal: Signal) -> bool {
        match signal {
            Signal::Say(line, delivery) => {
                self.lines.push_back((line, delivery));
                true
            }
            Signal::Stop => {
                self.lines.clear();
                false
            }
            Signal::Ended => true,
        }
    }
}

/** The installed voices, best first: the system default, then by language and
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

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    use windows::core::{Interface, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{
        IMediaPlaybackSource, MediaPlayer, MediaPlayerAudioCategory, MediaPlayerFailedEventArgs,
    };
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    use super::{Delivery, Queue, Signal, VoiceInfo};

    pub fn voices() -> windows::core::Result<Vec<VoiceInfo>> {
        start_thread();
        let default_id = SpeechSynthesizer::DefaultVoice()
            .and_then(|voice| voice.Id())
            .map(|id| id.to_string())
            .unwrap_or_default();
        let mut found: Vec<VoiceInfo> = SpeechSynthesizer::AllVoices()?
            .into_iter()
            .filter_map(|voice| info(&voice).ok())
            .collect();
        found.sort_by(|a, b| {
            (b.id == default_id)
                .cmp(&(a.id == default_id))
                .then_with(|| a.language.cmp(&b.language))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(found)
    }

    fn info(voice: &VoiceInformation) -> windows::core::Result<VoiceInfo> {
        Ok(VoiceInfo {
            id: voice.Id()?.to_string(),
            name: voice.DisplayName()?.to_string(),
            language: voice.Language()?.to_string(),
        })
    }

    fn start_thread() {
        // SAFETY: called at the start of a thread that owns no other COM state.
        if let Err(error) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            tracing::debug!(%error, "the voice thread was already initialized");
        }
    }

    pub fn speak_lines(
        signals: &mpsc::Receiver<Signal>,
        ended: mpsc::Sender<Signal>,
        speaking: &AtomicBool,
    ) -> windows::core::Result<()> {
        start_thread();
        let synthesizer = SpeechSynthesizer::new()?;
        let player = MediaPlayer::new()?;
        if let Err(error) = player.SetAudioCategory(MediaPlayerAudioCategory::Speech) {
            tracing::debug!(%error, "could not mark playback as speech");
        }
        let finished = ended.clone();
        let ended_token = player.MediaEnded(&TypedEventHandler::<
            MediaPlayer,
            windows::core::IInspectable,
        >::new(move |_, _| {
            let _ = finished.send(Signal::Ended);
            Ok(())
        }))?;
        let failed_token = player.MediaFailed(&TypedEventHandler::<
            MediaPlayer,
            MediaPlayerFailedEventArgs,
        >::new(move |_, _| {
            tracing::warn!("a spoken line could not be played");
            let _ = ended.send(Signal::Ended);
            Ok(())
        }))?;

        let result = serve(&synthesizer, &player, signals, speaking);

        let _ = player.RemoveMediaEnded(ended_token);
        let _ = player.RemoveMediaFailed(failed_token);
        let _ = player.Close();
        let _ = synthesizer.Close();
        result
    }

    /// Speaks queued lines until every sender is gone.
    fn serve(
        synthesizer: &SpeechSynthesizer,
        player: &MediaPlayer,
        signals: &mpsc::Receiver<Signal>,
        speaking: &AtomicBool,
    ) -> windows::core::Result<()> {
        let mut queue = Queue::new();
        let mut voice = String::new();
        loop {
            let Some((line, delivery)) = queue.lines.pop_front() else {
                speaking.store(false, Ordering::Relaxed);
                match signals.recv() {
                    Ok(signal) => {
                        queue.take(signal);
                        continue;
                    }
                    Err(_) => return Ok(()),
                }
            };
            speaking.store(true, Ordering::Relaxed);
            configure(synthesizer, &delivery, &mut voice);
            let source = match synthesize(synthesizer, &line) {
                Ok(source) => source,
                Err(error) => {
                    tracing::warn!(%error, "could not speak a line");
                    continue;
                }
            };
            // A stop that came in while the line was being made means it is not wanted.
            if !drain(signals, &mut queue) {
                continue;
            }
            player.SetVolume(delivery.volume)?;
            player.SetSource(&source)?;
            player.Play()?;
            if !wait_until_played(signals, &mut queue) {
                let _ = player.Pause();
            }
        }
    }

    fn configure(synthesizer: &SpeechSynthesizer, delivery: &Delivery, current: &mut String) {
        if delivery.voice != *current {
            let chosen = SpeechSynthesizer::AllVoices().ok().and_then(|all| {
                all.into_iter()
                    .find(|voice| voice.Id().is_ok_and(|id| id == delivery.voice.as_str()))
            });
            let voice = match chosen {
                Some(voice) => Some(voice),
                None => SpeechSynthesizer::DefaultVoice().ok(),
            };
            if let Some(voice) = voice {
                if let Err(error) = synthesizer.SetVoice(&voice) {
                    tracing::debug!(%error, "could not change the voice");
                }
            }
            current.clone_from(&delivery.voice);
        }
        if let Ok(options) = synthesizer.Options() {
            if let Err(error) = options.SetSpeakingRate(delivery.rate) {
                tracing::debug!(%error, "could not set the speaking rate");
            }
        }
    }

    fn synthesize(
        synthesizer: &SpeechSynthesizer,
        line: &str,
    ) -> windows::core::Result<IMediaPlaybackSource> {
        let stream = synthesizer
            .SynthesizeTextToStreamAsync(&HSTRING::from(line))?
            .get()?;
        let content_type = stream.ContentType()?;
        MediaSource::CreateFromStream(&stream, &content_type)?.cast()
    }

    /// Takes every waiting signal; false if one of them was a stop.
    fn drain(signals: &mpsc::Receiver<Signal>, queue: &mut Queue) -> bool {
        let mut keep = true;
        while let Ok(signal) = signals.try_recv() {
            if matches!(signal, Signal::Ended) {
                continue;
            }
            keep &= queue.take(signal);
        }
        keep
    }

    /// Waits for the line to end; false if it was stopped first.
    fn wait_until_played(signals: &mpsc::Receiver<Signal>, queue: &mut Queue) -> bool {
        loop {
            match signals.recv() {
                Ok(Signal::Ended) => return true,
                Ok(signal) => {
                    if !queue.take(signal) {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use super::{Signal, VoiceInfo};

    /// This system has no voices Dendri can use yet.
    pub fn voices() -> Result<Vec<VoiceInfo>, String> {
        Ok(Vec::new())
    }

    /// No voice here yet: lines are taken and dropped so callers never block.
    pub fn speak_lines(
        signals: &mpsc::Receiver<Signal>,
        _ended: mpsc::Sender<Signal>,
        _speaking: &AtomicBool,
    ) -> Result<(), String> {
        while signals.recv().is_ok() {}
        Ok(())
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
    fn a_stop_drops_every_waiting_line() {
        let mut queue = Queue::new();
        assert!(queue.take(Signal::Say("one".into(), Delivery::default())));
        assert!(queue.take(Signal::Say("two".into(), Delivery::default())));
        assert_eq!(queue.lines.len(), 2);
        assert!(!queue.take(Signal::Stop));
        assert!(queue.lines.is_empty());
        assert!(queue.take(Signal::Ended));
    }

    #[test]
    fn a_speaker_takes_lines_and_stops_without_blocking() {
        let speaker = Speaker::start();
        speaker.say("   ", &Delivery::default());
        speaker.say("Testing.", &Delivery::default());
        speaker.stop();
        assert!(!speaker.is_speaking());
    }

    /** On Windows, every listed voice can turn a short line into audio. CI images
    may have no voices, in which case there is nothing to check. */
    #[cfg(windows)]
    #[test]
    fn installed_voices_can_speak() {
        use windows::core::HSTRING;
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;

        let found = voices();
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
