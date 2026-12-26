/*!
    Dendri's spoken voice. This is the one place that turns text into speech, so a
    different engine only has to replace what is behind `Speaker` and `voices`.

    On Windows Dendri speaks with its own offline voice (`dendri_voice`) when the
    voice files are installed beside the app, and with the voices that ship with
    Windows otherwise, or when the user picks one of those. Other systems have
    no voice yet: `voices` is empty and `Speaker` stays silent.

    A `Speaker` owns two threads. The maker turns queued lines into sound ahead
    of time, a whole sentence at a time so it keeps its natural rise and fall.
    The player pushes made sentences into one continuous stream to the speakers
    (`playback`), so they follow each other with no gap. When Dendri's voice is
    made slower than it plays, as on a slow processor, the player waits until
    enough is made to play the rest without stopping, using how fast recent
    lines were made. `stop` drops the queue and silences Dendri at once, so the
    user can cut it off by talking or pressing Esc twice.
*/

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

/// Ids of Dendri's own voices start with this.
pub const BUILT_IN_PREFIX: &str = "dendri:";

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

/// One made line: mono samples, -1 to 1, and how long making them took.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
struct Sound {
    samples: Vec<f32>,
    rate: u32,
    making: std::time::Duration,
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

    /** Queues a line after anything already queued. A very long sentence is
    cut after a comma or the like so it is not made in one slow piece; any
    other sentence is made whole, which keeps it sounding natural. */
    pub fn say(&self, line: &str, delivery: &Delivery) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let delivery = delivery.clamped();
        for part in pieces(line) {
            // The thread only goes away if speech could not start, which was logged.
            let _ = self.signals.send(Signal::Say(part, delivery.clone()));
        }
    }

    /** Loads the voice `delivery` uses in the background, so the first line
    spoken with it starts without waiting for the voice to load. */
    pub fn prepare(&self, delivery: &Delivery) {
        let _ = self.signals.send(Signal::Prepare(delivery.clamped()));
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

/** Longest piece made at once, in characters. Nearly every sentence fits, so
it is made whole; a longer one is cut where a short pause already belongs. */
const PIECE_CHARS: usize = 220;
/// Shortest piece worth its own pause, so a line is never cut into scraps.
const MIN_PIECE_CHARS: usize = 40;
/// Marks a spoken line may be cut after, where a short pause already belongs.
const CLAUSE_MARKS: &str = ",;:\u{2014}";

/// Whether a delivery asks for Dendri's own voice rather than a Windows one.
#[cfg_attr(not(windows), allow(dead_code))]
fn wants_own(delivery: &Delivery) -> bool {
    delivery.voice.is_empty() || delivery.voice.starts_with(BUILT_IN_PREFIX)
}

/** Cuts a line into pieces of at most `PIECE_CHARS`: after a clause mark
where it can, else at a space, never mid-word, and never leaving a piece
shorter than `MIN_PIECE_CHARS`. Lines that fit stay whole. */
fn pieces(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.trim().chars().collect();
    let mut found = Vec::new();
    let mut start = 0;
    while chars.len() - start > PIECE_CHARS {
        let Some(cut) = cut_point(&chars, start, PIECE_CHARS) else {
            break;
        };
        found.push(
            chars[start..=cut]
                .iter()
                .collect::<String>()
                .trim()
                .to_owned(),
        );
        start = cut + 1;
        while chars.get(start).is_some_and(|c| c.is_whitespace()) {
            start += 1;
        }
    }
    let rest: String = chars[start..].iter().collect();
    if !rest.trim().is_empty() {
        found.push(rest.trim().to_owned());
    }
    found
}

/// Where the piece starting at `start` ends: the index of its last character.
fn cut_point(chars: &[char], start: usize, limit: usize) -> Option<usize> {
    let fits = |at: usize| {
        at + 1 - start >= MIN_PIECE_CHARS
            && chars.len() - (at + 1) >= MIN_PIECE_CHARS
            && chars.get(at + 1).is_some_and(|c| c.is_whitespace())
    };
    let window = start..(start + limit).min(chars.len());
    window
        .clone()
        .rev()
        .find(|&at| CLAUSE_MARKS.contains(chars[at]) && fits(at))
        .or_else(|| {
            window
                .rev()
                .find(|&at| !chars[at].is_whitespace() && fits(at))
        })
}

/** How fast the voice is made on this computer, learned from recent lines,
and so how much has to be made before playing can start without a stop. */
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pace {
    /// Seconds spent making one second of sound; above 1 the voice is made slower than it plays.
    making_per_sec: f32,
    /// Seconds of sound per character of text.
    secs_per_char: f32,
}

/// What a computer is assumed to manage before its first line is timed.
#[cfg_attr(not(windows), allow(dead_code))]
const FIRST_PACE: Pace = Pace {
    making_per_sec: 1.2,
    secs_per_char: 0.07,
};
/// How much each new line moves the learned pace.
const PACE_WEIGHT: f32 = 0.3;
/// Sound kept ahead beyond the estimate, for lines that take longer than usual.
const SAFETY_SECS: f32 = 0.3;
/// The longest Dendri waits to start: a long reply may pause once rather than keep the user waiting.
const LONGEST_WAIT_SECS: f32 = 8.0;

#[cfg_attr(not(windows), allow(dead_code))]
impl Pace {
    /// Learns from one made line of `chars` characters.
    fn learn(&mut self, sound: &Sound, chars: usize) {
        let secs = sound.secs();
        if secs <= 0.0 || chars == 0 {
            return;
        }
        let making = sound.making.as_secs_f32() / secs;
        let per_char = secs / chars as f32;
        self.making_per_sec += PACE_WEIGHT * (making - self.making_per_sec);
        self.secs_per_char += PACE_WEIGHT * (per_char - self.secs_per_char);
    }

    /** Whether `ready_secs` of made sound can start playing while `waiting_chars`
    characters are still to be made, without running out before they are. */
    fn can_start(&self, ready_secs: f32, waiting_chars: usize) -> bool {
        if ready_secs <= 0.0 {
            return false;
        }
        if waiting_chars == 0 || ready_secs >= LONGEST_WAIT_SECS {
            return true;
        }
        let waiting_secs = waiting_chars as f32 * self.secs_per_char;
        let short_by = (self.making_per_sec - 1.0).max(0.0) * waiting_secs;
        ready_secs >= short_by + SAFETY_SECS.min(short_by)
    }
}

/// One queued line and its sound once the maker has it.
#[cfg_attr(not(windows), allow(dead_code))]
struct Queued {
    id: u64,
    volume: f64,
    chars: usize,
    /// None while being made; Some(None) when making it failed.
    sound: Option<Option<Sound>>,
}

/// Lines waiting to be played, in order. Only Windows speaks so far.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Default)]
struct Queue {
    lines: VecDeque<Queued>,
    next_id: u64,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Queue {
    /// Adds a line and returns its id, which the maker's answer will carry.
    fn push(&mut self, volume: f64, chars: usize) -> u64 {
        self.next_id += 1;
        self.lines.push_back(Queued {
            id: self.next_id,
            volume,
            chars,
            sound: None,
        });
        self.next_id
    }

    /// Stores the maker's sound; answers for dropped lines are ignored.
    fn fill(&mut self, id: u64, sound: Option<Sound>) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
            line.sound = Some(sound);
        }
    }

    /// How many characters the line with `id` has, while it is queued.
    fn chars(&self, id: u64) -> Option<usize> {
        self.lines
            .iter()
            .find(|line| line.id == id)
            .map(|line| line.chars)
    }

    /** The next line ready to play with its volume, skipping lines that failed.
    None while the front line is still being made. */
    fn next_ready(&mut self) -> Option<(Sound, f64)> {
        loop {
            match self.lines.front()?.sound {
                None => return None,
                Some(None) => {
                    self.lines.pop_front();
                }
                Some(Some(_)) => {
                    let line = self.lines.pop_front()?;
                    return line.sound.flatten().map(|sound| (sound, line.volume));
                }
            }
        }
    }

    /// The front line's sample rate once it is made.
    fn next_rate(&self) -> Option<u32> {
        self.lines
            .iter()
            .find_map(|line| match &line.sound {
                None => Some(None),
                Some(None) => None,
                Some(Some(sound)) => Some(Some(sound.rate)),
            })
            .flatten()
    }

    /// Characters still being made.
    fn waiting_chars(&self) -> usize {
        self.lines
            .iter()
            .filter(|line| line.sound.is_none())
            .map(|line| line.chars)
            .sum()
    }

    fn clear(&mut self) {
        self.lines.clear();
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// Mono samples of a WAV file, -1 to 1, and their rate. Reads 16-bit and float sound.
#[cfg_attr(not(windows), allow(dead_code))]
fn decode_wav(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = bytes.get(at + 8..(at + 8).saturating_add(size).min(bytes.len()))?;
        if id == b"fmt " && body.len() >= 16 {
            let word = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
            format = Some((word(0), word(2), rate, word(14)));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = format?;
            let channels = usize::from(channels.max(1));
            let values: Vec<f32> = match bits {
                16 => body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| f32::from(i16::from_le_bytes(pair)) / 32_768.0)
                    .collect(),
                32 if tag != 1 => body
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&four| f32::from_le_bytes(four))
                    .collect(),
                _ => return None,
            };
            let mono = values
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32)
                .collect();
            return Some((mono, rate));
        }
        at += 8 + size + size % 2;
    }
    None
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

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};

    use dendri_voice::{Engine, VoiceConfig};
    use windows::core::HSTRING;
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
    use windows::Storage::Streams::DataReader;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    use super::{
        decode_wav, wants_own, Delivery, Pace, Queue, Signal, Sound, SpeakingState, VoiceInfo,
        FIRST_PACE,
    };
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
        loop {
            pump(&mut queue, &mut stream, &pace, &mut playing);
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
                    let line = queue.push(delivery.volume, text.chars().count());
                    state.busy.store(true, Ordering::Relaxed);
                    let order = Order {
                        line: Some(line),
                        stops: stops.load(Ordering::Relaxed),
                        text,
                        delivery,
                    };
                    // The maker only goes away with this thread.
                    let _ = orders.send(order);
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
                Signal::Stop => {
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
    playing it carries on until it runs dry; then it waits again for enough. */
    fn pump(queue: &mut Queue, stream: &mut Option<Playback>, pace: &Pace, playing: &mut bool) {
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
            return;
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
        if !*playing && pace.can_start(ready, queue.waiting_chars()) {
            *playing = true;
            tracing::debug!(ready_secs = ready, "Dendri starts speaking");
        }
        out.hold(!*playing);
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
}

#[cfg(not(windows))]
mod imp {
    use std::sync::mpsc;

    use super::{Signal, SpeakingState, VoiceInfo};

    /// This system has no voices Dendri can use yet.
    pub fn voices() -> Result<Vec<VoiceInfo>, String> {
        Ok(Vec::new())
    }

    /// No voice here yet: lines are taken and dropped so callers never block.
    pub fn play_lines(
        signals: &mpsc::Receiver<Signal>,
        _back: mpsc::Sender<Signal>,
        state: &SpeakingState,
    ) -> Result<(), String> {
        while signals.recv().is_ok() {
            state.quiet();
        }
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

    fn sound(samples: usize, rate: u32, making_ms: u64) -> Sound {
        Sound {
            samples: vec![0.1; samples],
            rate,
            making: std::time::Duration::from_millis(making_ms),
        }
    }

    #[test]
    fn lines_play_in_order_once_made_and_failed_ones_are_skipped() {
        let mut queue = Queue::default();
        let first = queue.push(1.0, 10);
        let second = queue.push(0.5, 20);
        let third = queue.push(0.8, 30);
        assert_eq!(queue.waiting_chars(), 60);
        assert_eq!(queue.chars(second), Some(20));
        queue.fill(second, Some(sound(2, 24_000, 1)));
        assert_eq!(
            queue.next_ready(),
            None,
            "the first line is still being made"
        );
        assert_eq!(queue.next_rate(), None);
        queue.fill(first, None);
        assert_eq!(queue.next_rate(), Some(24_000), "a failed line is skipped");
        assert_eq!(queue.next_ready(), Some((sound(2, 24_000, 1), 0.5)));
        assert_eq!(queue.next_ready(), None);
        queue.fill(third, Some(sound(3, 22_050, 1)));
        queue.fill(99, Some(sound(9, 1, 1)));
        assert_eq!(queue.chars(99), None, "dropped lines are ignored");
        assert_eq!(queue.next_ready(), Some((sound(3, 22_050, 1), 0.8)));
        assert!(queue.is_empty());
    }

    #[test]
    fn sentences_stay_whole_and_only_very_long_ones_are_cut() {
        assert_eq!(pieces("  Done.  "), ["Done."]);
        let line = "I opened the settings page for you, found the display section, \
                    and turned the night light on so the screen is warmer tonight.";
        assert_eq!(pieces(line), [line], "commas no longer cut a sentence");
        let long = format!("{line} {line} {line}").replace(". ", ", ");
        let cut = pieces(&long);
        assert!(cut.len() >= 2);
        assert_eq!(cut.join(" "), long);
        for piece in &cut {
            let length = piece.chars().count();
            assert!(
                (MIN_PIECE_CHARS..=PIECE_CHARS).contains(&length),
                "{piece:?}"
            );
        }
        assert!(
            cut[0].ends_with(','),
            "long sentences are cut after a clause mark"
        );
    }

    #[test]
    fn a_line_without_marks_is_cut_at_spaces_and_never_mid_word() {
        let words = "word ".repeat(120);
        let cut = pieces(&words);
        assert!(cut.iter().all(|piece| piece.chars().count() <= PIECE_CHARS));
        assert!(cut
            .iter()
            .all(|piece| piece.split(' ').all(|w| w == "word")));
        assert_eq!(cut.join(" "), words.trim());
        let one_word = "a".repeat(400);
        assert_eq!(pieces(&one_word), std::slice::from_ref(&one_word));
    }

    #[test]
    fn a_fast_computer_starts_at_once_and_a_slow_one_waits_just_enough() {
        let fast = Pace {
            making_per_sec: 0.5,
            secs_per_char: 0.07,
        };
        assert!(fast.can_start(1.0, 1000));
        assert!(!fast.can_start(0.0, 0), "nothing made, nothing to play");
        let slow = Pace {
            making_per_sec: 1.5,
            secs_per_char: 0.1,
        };
        // 100 characters still to make are 10 seconds of sound, made in 15: 5 seconds short.
        assert!(!slow.can_start(4.0, 100));
        assert!(slow.can_start(5.3, 100));
        assert!(
            slow.can_start(0.5, 0),
            "the last line plays as soon as it is made"
        );
        assert!(
            slow.can_start(LONGEST_WAIT_SECS, 100_000),
            "the wait has a limit"
        );
    }

    #[test]
    fn the_pace_learns_from_made_lines() {
        let mut pace = FIRST_PACE;
        let line = sound(24_000 * 2, 24_000, 4000);
        for _ in 0..30 {
            pace.learn(&line, 25);
        }
        assert!((pace.making_per_sec - 2.0).abs() < 0.01);
        assert!((pace.secs_per_char - 0.08).abs() < 0.001);
        let before = pace;
        pace.learn(&sound(0, 24_000, 10), 5);
        assert_eq!(pace, before, "an empty line teaches nothing");
    }

    #[test]
    fn wav_files_are_read_as_mono_samples() {
        let mut wav = dendri_voice::wav(&[0.5, -0.5, 0.0], 24_000);
        let (samples, rate) = decode_wav(&wav).expect("Dendri's own WAV reads");
        assert_eq!(rate, 24_000);
        assert_eq!(samples.len(), 3);
        assert!((samples[0] - 0.5).abs() < 0.01 && (samples[1] + 0.5).abs() < 0.01);
        wav[0] = b'X';
        assert_eq!(decode_wav(&wav), None);
        assert_eq!(decode_wav(b"RIFF"), None);
        let mut stereo = Vec::new();
        stereo.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        stereo.extend_from_slice(&16_u32.to_le_bytes());
        for value in [1_u16, 2] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        stereo.extend_from_slice(&16_000_u32.to_le_bytes());
        stereo.extend_from_slice(&64_000_u32.to_le_bytes());
        for value in [4_u16, 16] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        stereo.extend_from_slice(b"data");
        stereo.extend_from_slice(&4_u32.to_le_bytes());
        for value in [16_384_i16, 0] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        let (mono, rate) = decode_wav(&stereo).expect("16-bit stereo reads");
        assert_eq!(rate, 16_000);
        assert_eq!(mono, [0.25]);
    }

    #[test]
    fn numbers_with_commas_are_not_cut() {
        let line = format!("{} 1,000,000 dollars were moved.", "Exactly ".repeat(30));
        assert!(pieces(&line).iter().all(|piece| !piece.starts_with("000")));
    }

    #[test]
    fn a_stop_drops_every_waiting_line() {
        let mut queue = Queue::default();
        let line = queue.push(1.0, 5);
        queue.push(1.0, 5);
        queue.clear();
        queue.fill(line, Some(sound(1, 24_000, 1)));
        assert_eq!(queue.chars(line), None);
        assert!(queue.is_empty());
        assert_eq!(queue.next_ready(), None);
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
            language: "en-US".into(),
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
