use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use dendri_voice::{Engine, VoiceConfig};
use windows::core::HSTRING;
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use super::kept::KeptLines;
use super::pace::{Pace, FIRST_PACE};
use super::pieces::pieces;
use super::queue::Queue;
use super::wav::decode_wav;
use super::{wants_own, Delivery, Signal, Sound, SpeakingState, VoiceInfo};
use crate::playback::Playback;

/// The language of Dendri's own voices.
const BUILT_IN_LANGUAGE: &str = "en-US";
/// How often the player looks at the stream while nothing is said to it.
const CHECK_EVERY: Duration = Duration::from_millis(20);

/** A line for the maker, tagged with the stop count it was asked under. An
order with no line only loads the voice. */
struct Order {
    line: Option<u64>,
    stops: u64,
    text: String,
    delivery: Delivery,
}

pub fn voices() -> windows::core::Result<Vec<VoiceInfo>> {
    start_thread();
    let mut found = built_in_voices();
    let default_id = SpeechSynthesizer::DefaultVoice()
        .and_then(|voice| voice.Id())
        .map(|id| id.to_string())
        .unwrap_or_default();
    let mut system: Vec<VoiceInfo> = SpeechSynthesizer::AllVoices()?
        .into_iter()
        .filter_map(|voice| info(&voice).ok())
        .collect();
    system.sort_by(|a, b| {
        (b.id == default_id)
            .cmp(&(a.id == default_id))
            .then_with(|| a.language.cmp(&b.language))
            .then_with(|| a.name.cmp(&b.name))
    });
    found.extend(system);
    Ok(found)
}

/// Dendri's own voices, when their files are installed.
fn built_in_voices() -> Vec<VoiceInfo> {
    let Ok(config) = VoiceConfig::built_in() else {
        return Vec::new();
    };
    if dendri_voice::voice_dir(&config).is_none() {
        return Vec::new();
    }
    config
        .voices
        .iter()
        .map(|voice| VoiceInfo {
            id: voice.id.clone(),
            name: voice.name.clone(),
            language: BUILT_IN_LANGUAGE.to_owned(),
        })
        .collect()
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

pub fn play_lines(
    signals: &mpsc::Receiver<Signal>,
    back: mpsc::Sender<Signal>,
    state: &SpeakingState,
) -> windows::core::Result<()> {
    start_thread();
    let stops = Arc::new(AtomicU64::new(0));
    let (orders, taken) = mpsc::channel::<Order>();
    let maker_stops = Arc::clone(&stops);
    let maker = thread::Builder::new()
        .name("dendri-voice-maker".into())
        .spawn(move || make_lines(&taken, &back, &maker_stops));
    if let Err(error) = maker {
        tracing::warn!(%error, "could not start the voice maker");
        return Ok(());
    }
    serve(signals, &orders, &stops, state);
    Ok(())
}

/** Hands made lines to the sound stream in order until every sender is gone,
holding the stream until enough is made to play without stopping. */
fn serve(
    signals: &mpsc::Receiver<Signal>,
    orders: &mpsc::Sender<Order>,
    stops: &AtomicU64,
    state: &SpeakingState,
) {
    let mut queue = Queue::default();
    let mut pace = FIRST_PACE;
    let mut stream: Option<Playback> = None;
    let mut playing = false;
    let mut timed_from: Option<Instant> = None;
    loop {
        if pump(&mut queue, &mut stream, &pace, &mut playing) {
            if let Some(since) = timed_from.take() {
                tracing::info!(
                    elapsed_ms = since.elapsed().as_millis(),
                    "first sound of the reply"
                );
            }
        }
        let sounding = stream.as_ref().is_some_and(Playback::is_sounding);
        let queued = stream.as_ref().is_some_and(|out| out.queued_secs() > 0.0);
        state
            .busy
            .store(sounding || queued || !queue.is_empty(), Ordering::Relaxed);
        state.audible.store(sounding, Ordering::Relaxed);
        let signal = match signals.recv_timeout(CHECK_EVERY) {
            Ok(signal) => signal,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        match signal {
            Signal::Say(text, delivery) => {
                let breaks_silence = queue.is_empty() && !sounding && !queued;
                state.busy.store(true, Ordering::Relaxed);
                for text in pieces(&text, breaks_silence) {
                    let line = queue.push(delivery.volume, text.chars().count());
                    let order = Order {
                        line: Some(line),
                        stops: stops.load(Ordering::Relaxed),
                        text,
                        delivery: delivery.clone(),
                    };
                    // The maker only goes away with this thread.
                    let _ = orders.send(order);
                }
            }
            Signal::Prepare(delivery) => {
                let order = Order {
                    line: None,
                    stops: stops.load(Ordering::Relaxed),
                    text: String::new(),
                    delivery,
                };
                let _ = orders.send(order);
            }
            Signal::Made { line, sound } => {
                if let (Some(chars), Some(sound)) = (queue.chars(line), &sound) {
                    pace.learn(sound, chars);
                }
                queue.fill(line, sound);
            }
            Signal::TimeFrom(since) => timed_from = Some(since),
            Signal::Stop => {
                timed_from = None;
                stops.fetch_add(1, Ordering::Relaxed);
                queue.clear();
                playing = false;
                if let Some(out) = &stream {
                    out.hold(true);
                    out.clear();
                }
            }
        }
    }
}

/** Moves made lines into the stream and decides whether it plays. Once
playing it carries on until it runs dry; then it waits again for enough.
Returns whether it started playing now. */
fn pump(queue: &mut Queue, stream: &mut Option<Playback>, pace: &Pace, playing: &mut bool) -> bool {
    if let Some(rate) = queue.next_rate() {
        let idle = stream
            .as_ref()
            .is_none_or(|out| out.queued_secs() <= 0.0 && !out.is_sounding());
        let other_rate = stream.as_ref().is_none_or(|out| out.rate() != rate);
        // A voice with another rate gets its own stream once the last one has finished.
        if other_rate && idle {
            let opened = Playback::start(rate);
            opened.hold(true);
            *stream = Some(opened);
            *playing = false;
        }
    }
    let Some(out) = stream.as_ref() else {
        return false;
    };
    while queue.next_rate() == Some(out.rate()) {
        let Some((sound, volume)) = queue.next_ready() else {
            break;
        };
        let loudness = volume as f32;
        let scaled: Vec<f32> = sound
            .samples
            .iter()
            .map(|sample| sample * loudness)
            .collect();
        out.push(&scaled);
    }
    let ready = out.queued_secs();
    if *playing && ready <= 0.0 {
        *playing = false;
    }
    let starts = !*playing && pace.can_start(ready, queue.waiting());
    if starts {
        *playing = true;
        tracing::debug!(ready_secs = ready, "Dendri starts speaking");
    }
    out.hold(!*playing);
    starts
}

/** Makes each ordered line into sound, skipping lines asked for before the
latest stop. Dendri's own voice loads on its first line and is let go after
`VOICE_IDLE` with nothing to say, which frees a few hundred megabytes; if it
cannot load, Windows' voice speaks instead. */
fn make_lines(orders: &mpsc::Receiver<Order>, made: &mpsc::Sender<Signal>, stops: &AtomicU64) {
    start_thread();
    let mut maker = Maker::default();
    loop {
        let order = match orders.recv_timeout(VOICE_IDLE) {
            Ok(order) => order,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                maker.kept.clear();
                if maker.engine.take().is_some() {
                    tracing::info!("let Dendri's voice go after a quiet spell");
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let Some(line) = order.line else {
            maker.prepare(&order.delivery);
            continue;
        };
        if order.stops != stops.load(Ordering::Relaxed) {
            continue;
        }
        let sound = maker.make(&order.text, &order.delivery);
        if made.send(Signal::Made { line, sound }).is_err() {
            return;
        }
    }
}

/** How long Dendri's own voice stays loaded with nothing to say. Loading it
again takes a moment, and a run asks for it as it starts, so the first reply
after a quiet spell is rarely held up. */
const VOICE_IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Maker {
    engine: Option<Engine>,
    /// Short lines in Dendri's own voices, made before.
    kept: KeptLines,
    /// Set once Dendri's own voice failed to load, so it is not retried every line.
    engine_failed: bool,
    synthesizer: Option<SpeechSynthesizer>,
    /// The Windows voice the synthesizer is set to, once one is.
    system_voice: Option<String>,
}

impl Maker {
    fn prepare(&mut self, delivery: &Delivery) {
        if wants_own(delivery) {
            self.engine();
        }
    }

    fn make(&mut self, text: &str, delivery: &Delivery) -> Option<Sound> {
        let started = Instant::now();
        if wants_own(delivery) {
            if let Some(sound) = self.kept.get(text, delivery) {
                return Some(sound);
            }
            if let Some(engine) = self.engine() {
                match engine.speak(text, &delivery.voice, delivery.rate as f32) {
                    Ok(speech) => {
                        let sound = Sound {
                            samples: speech.samples,
                            rate: speech.sample_rate,
                            making: started.elapsed(),
                        };
                        // Above 1.0 the voice is made slower than it plays.
                        let realtime = sound.making.as_secs_f32() / sound.secs().max(0.001);
                        tracing::info!(
                            characters = text.chars().count(),
                            elapsed_ms = sound.making.as_millis(),
                            audio_ms = (sound.secs() * 1000.0) as u64,
                            realtime = format!("{realtime:.2}"),
                            "made a spoken line"
                        );
                        self.kept.keep(text, delivery, &sound);
                        return Some(sound);
                    }
                    Err(error) => tracing::warn!(%error, "Dendri's voice could not say a line"),
                }
            }
        }
        let system = if wants_own(delivery) {
            ""
        } else {
            delivery.voice.as_str()
        };
        let made = self
            .system_line(text, system, delivery.rate)
            .map_err(|error| error.to_string())
            .and_then(|wav| {
                decode_wav(&wav)
                    .ok_or_else(|| "Windows' voice made sound Dendri cannot read".to_owned())
            });
        match made {
            Ok((samples, rate)) => Some(Sound {
                samples,
                rate,
                making: started.elapsed(),
            }),
            Err(error) => {
                tracing::warn!(%error, "could not speak a line");
                None
            }
        }
    }

    fn engine(&mut self) -> Option<&mut Engine> {
        if self.engine.is_none() && !self.engine_failed {
            match Engine::load() {
                Ok(engine) => self.engine = Some(engine),
                Err(error) => {
                    tracing::warn!(%error, "Dendri's own voice is unavailable; using Windows' voice");
                    self.engine_failed = true;
                }
            }
        }
        self.engine.as_mut()
    }

    fn system_line(
        &mut self,
        text: &str,
        voice: &str,
        rate: f64,
    ) -> windows::core::Result<Vec<u8>> {
        let synthesizer = match &self.synthesizer {
            Some(synthesizer) => synthesizer.clone(),
            None => {
                let created = SpeechSynthesizer::new()?;
                self.synthesizer = Some(created.clone());
                created
            }
        };
        if self.system_voice.as_deref() != Some(voice) {
            let chosen = SpeechSynthesizer::AllVoices().ok().and_then(|all| {
                all.into_iter()
                    .find(|candidate| candidate.Id().is_ok_and(|id| id == voice))
            });
            let picked = match chosen {
                Some(picked) => Some(picked),
                None => SpeechSynthesizer::DefaultVoice().ok(),
            };
            if let Some(picked) = picked {
                if let Err(error) = synthesizer.SetVoice(&picked) {
                    tracing::debug!(%error, "could not change the voice");
                }
            }
            self.system_voice = Some(voice.to_owned());
        }
        if let Ok(options) = synthesizer.Options() {
            if let Err(error) = options.SetSpeakingRate(rate) {
                tracing::debug!(%error, "could not set the speaking rate");
            }
        }
        let stream = synthesizer
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
            .get()?;
        let size = u32::try_from(stream.Size()?).unwrap_or(u32::MAX);
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.get()?;
        let mut audio = vec![0; size as usize];
        reader.ReadBytes(&mut audio)?;
        Ok(audio)
    }
}
