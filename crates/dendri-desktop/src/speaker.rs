/*!
    Dendri's spoken voice. This is the one place that turns text into speech, so a
    different engine only has to replace what is behind `Speaker` and `voices`.

    On Windows Dendri speaks with its own offline voice (`dendri_voice`) when the
    voice files are installed beside the app, and with the voices that ship with
    Windows otherwise, or when the user picks one of those. Other systems have
    no voice yet: `voices` is empty and `Speaker` stays silent.

    A `Speaker` owns two threads. The maker turns queued lines into audio ahead
    of time, so the next sentence is ready when the current one ends; the player
    plays them in order. `stop` drops the queue and silences the current line at
    once, so the user can cut Dendri off by talking or pressing Esc twice.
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
    /// The current line finished playing.
    #[cfg_attr(not(windows), allow(dead_code))]
    Ended,
    /// Load the voice this delivery uses, ahead of its first line.
    #[cfg_attr(not(windows), allow(dead_code))]
    Prepare(Delivery),
    /// The maker finished a line: WAV bytes, or None when it could not be made.
    #[cfg_attr(not(windows), allow(dead_code))]
    Made {
        line: u64,
        audio: Option<Vec<u8>>,
    },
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

    /** Queues a line after anything already queued. Dendri's own voice gets a
    long line in pieces cut at commas and the like, so the first piece plays
    while the rest is still being made. When nothing is playing, the first
    piece is kept short, because the user hears nothing until it is made. */
    pub fn say(&self, line: &str, delivery: &Delivery) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let delivery = delivery.clamped();
        let parts = if wants_own(&delivery) {
            let first = if self.is_speaking() {
                PIECE_CHARS
            } else {
                FIRST_PIECE_CHARS
            };
            pieces(line, first)
        } else {
            vec![line.to_owned()]
        };
        for part in parts {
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

/** Longest first piece when Dendri starts talking, in characters. On a slow
processor the voice is made at about its own length, so this is roughly two
seconds of waiting before the first sound. */
const FIRST_PIECE_CHARS: usize = 32;
/// Longest second piece: made while the first plays, so it may only be a little longer.
const SECOND_PIECE_CHARS: usize = 80;
/// Longest later piece; these are made while earlier ones play.
const PIECE_CHARS: usize = 140;
/// Shortest piece worth its own pause, so a line is never cut into scraps.
const MIN_PIECE_CHARS: usize = 20;
/// Marks a spoken line may be cut after, where a short pause already belongs.
const CLAUSE_MARKS: &str = ",;:\u{2014}";

/// Whether a delivery asks for Dendri's own voice rather than a Windows one.
fn wants_own(delivery: &Delivery) -> bool {
    delivery.voice.is_empty() || delivery.voice.starts_with(BUILT_IN_PREFIX)
}

/** Cuts a line into pieces Dendri's own voice can start on sooner: after a
clause mark where it can, else at a space, never mid-word, and never leaving
a piece shorter than `MIN_PIECE_CHARS`. The first piece is at most `first`
characters, the next at most `SECOND_PIECE_CHARS` and the rest at most
`PIECE_CHARS`. Short lines stay whole. */
fn pieces(line: &str, first: usize) -> Vec<String> {
    let chars: Vec<char> = line.trim().chars().collect();
    let mut found = Vec::new();
    let mut start = 0;
    let mut limit = first;
    while chars.len() - start > limit {
        let Some(cut) = cut_point(&chars, start, limit) else {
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
        limit = if found.len() == 1 {
            SECOND_PIECE_CHARS.max(first)
        } else {
            PIECE_CHARS
        };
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

/// One queued line and its audio once the maker has it.
#[cfg_attr(not(windows), allow(dead_code))]
struct Queued {
    id: u64,
    volume: f64,
    /// None while being made; Some(None) when making it failed.
    audio: Option<Option<Vec<u8>>>,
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
    fn push(&mut self, volume: f64) -> u64 {
        self.next_id += 1;
        self.lines.push_back(Queued {
            id: self.next_id,
            volume,
            audio: None,
        });
        self.next_id
    }

    /// Stores the maker's audio; answers for dropped lines are ignored.
    fn fill(&mut self, id: u64, audio: Option<Vec<u8>>) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
            line.audio = Some(audio);
        }
    }

    /** The next line ready to play with its volume, skipping lines that failed.
    None while the front line is still being made. */
    fn next_ready(&mut self) -> Option<(Vec<u8>, f64)> {
        loop {
            match self.lines.front()?.audio {
                None => return None,
                Some(None) => {
                    self.lines.pop_front();
                }
                Some(Some(_)) => {
                    let line = self.lines.pop_front()?;
                    return line.audio.flatten().map(|audio| (audio, line.volume));
                }
            }
        }
    }

    fn clear(&mut self) {
        self.lines.clear();
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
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

    use dendri_voice::{Engine, VoiceConfig};
    use windows::core::{Interface, HSTRING};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{
        IMediaPlaybackSource, MediaPlaybackState, MediaPlayer, MediaPlayerAudioCategory,
        MediaPlayerFailedEventArgs,
    };
    use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    use super::{wants_own, Delivery, Queue, Signal, SpeakingState, VoiceInfo};

    /// The language of Dendri's own voices.
    const BUILT_IN_LANGUAGE: &str = "en-US";
    /// How the made audio is labeled for playback.
    const AUDIO_TYPE: &str = "audio/wav";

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
        let made = back.clone();
        let maker = thread::Builder::new()
            .name("dendri-voice-maker".into())
            .spawn(move || make_lines(&taken, &made, &maker_stops));
        if let Err(error) = maker {
            tracing::warn!(%error, "could not start the voice maker");
            return Ok(());
        }

        let player = MediaPlayer::new()?;
        if let Err(error) = player.SetAudioCategory(MediaPlayerAudioCategory::Speech) {
            tracing::debug!(%error, "could not mark playback as speech");
        }
        let finished = back.clone();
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
            let _ = back.send(Signal::Ended);
            Ok(())
        }))?;

        let result = serve(&player, signals, &orders, &stops, state);

        let _ = player.RemoveMediaEnded(ended_token);
        let _ = player.RemoveMediaFailed(failed_token);
        let _ = player.Close();
        result
    }

    /// Plays made lines in order until every sender is gone.
    fn serve(
        player: &MediaPlayer,
        signals: &mpsc::Receiver<Signal>,
        orders: &mpsc::Sender<Order>,
        stops: &AtomicU64,
        state: &SpeakingState,
    ) -> windows::core::Result<()> {
        let mut queue = Queue::default();
        let mut playing = false;
        loop {
            if !playing {
                if let Some((audio, volume)) = queue.next_ready() {
                    match play(player, &audio, volume) {
                        Ok(()) => playing = true,
                        Err(error) => tracing::warn!(%error, "could not play a spoken line"),
                    }
                    continue;
                }
            }
            state
                .busy
                .store(playing || !queue.is_empty(), Ordering::Relaxed);
            state.audible.store(playing, Ordering::Relaxed);
            let Ok(signal) = signals.recv() else {
                return Ok(());
            };
            match signal {
                Signal::Say(text, delivery) => {
                    let line = queue.push(delivery.volume);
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
                Signal::Made { line, audio } => queue.fill(line, audio),
                Signal::Stop => {
                    stops.fetch_add(1, Ordering::Relaxed);
                    queue.clear();
                    if playing {
                        let _ = player.Pause();
                        playing = false;
                    }
                }
                // A line that ended just before a newer one started is not the newer one ending.
                Signal::Ended => playing = still_playing(player),
            }
        }
    }

    fn still_playing(player: &MediaPlayer) -> bool {
        player
            .PlaybackSession()
            .and_then(|session| session.PlaybackState())
            .is_ok_and(|state| state == MediaPlaybackState::Playing)
    }

    fn play(player: &MediaPlayer, audio: &[u8], volume: f64) -> windows::core::Result<()> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(audio)?;
        writer.StoreAsync()?.get()?;
        writer.FlushAsync()?.get()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let source: IMediaPlaybackSource =
            MediaSource::CreateFromStream(&stream, &HSTRING::from(AUDIO_TYPE))?.cast()?;
        player.SetVolume(volume)?;
        player.SetSource(&source)?;
        player.Play()
    }

    /** Makes each ordered line into WAV audio, skipping lines asked for before the
    latest stop. Dendri's own voice loads on its first line and stays loaded; if
    it cannot load, Windows' voice speaks instead. */
    fn make_lines(orders: &mpsc::Receiver<Order>, made: &mpsc::Sender<Signal>, stops: &AtomicU64) {
        start_thread();
        let mut maker = Maker::default();
        while let Ok(order) = orders.recv() {
            let Some(line) = order.line else {
                maker.prepare(&order.delivery);
                continue;
            };
            if order.stops != stops.load(Ordering::Relaxed) {
                continue;
            }
            let audio = maker.make(&order.text, &order.delivery);
            let answer = Signal::Made { line, audio };
            if made.send(answer).is_err() {
                return;
            }
        }
    }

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

        fn make(&mut self, text: &str, delivery: &Delivery) -> Option<Vec<u8>> {
            let own = wants_own(delivery);
            if own {
                let started = std::time::Instant::now();
                if let Some(engine) = self.engine() {
                    match engine.speak(text, &delivery.voice, delivery.rate as f32) {
                        Ok(speech) => {
                            let elapsed = started.elapsed();
                            let audio_ms = speech.samples.len() as u64 * 1000
                                / u64::from(speech.sample_rate.max(1));
                            // Above 1.0 the voice is made slower than it plays.
                            let realtime = elapsed.as_millis() as f64 / audio_ms.max(1) as f64;
                            tracing::info!(
                                characters = text.chars().count(),
                                elapsed_ms = elapsed.as_millis(),
                                audio_ms,
                                realtime = format!("{realtime:.2}"),
                                "made a spoken line"
                            );
                            return Some(dendri_voice::wav(&speech.samples, speech.sample_rate));
                        }
                        Err(error) => tracing::warn!(%error, "Dendri's voice could not say a line"),
                    }
                }
            }
            let system = if own { "" } else { delivery.voice.as_str() };
            match self.system_line(text, system, delivery.rate) {
                Ok(audio) => Some(audio),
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

    #[test]
    fn lines_play_in_order_once_made_and_failed_ones_are_skipped() {
        let mut queue = Queue::default();
        let first = queue.push(1.0);
        let second = queue.push(0.5);
        let third = queue.push(0.8);
        queue.fill(second, Some(vec![2]));
        assert_eq!(
            queue.next_ready(),
            None,
            "the first line is still being made"
        );
        queue.fill(first, None);
        assert_eq!(
            queue.next_ready(),
            Some((vec![2], 0.5)),
            "a failed line is skipped"
        );
        assert_eq!(queue.next_ready(), None);
        queue.fill(third, Some(vec![3]));
        queue.fill(99, Some(vec![9]));
        assert_eq!(queue.next_ready(), Some((vec![3], 0.8)));
        assert!(queue.is_empty());
    }

    #[test]
    fn long_lines_are_cut_after_clause_marks_and_short_ones_stay_whole() {
        assert_eq!(pieces("  Done.  ", FIRST_PIECE_CHARS), ["Done."]);
        let line = "I opened the settings page for you, found the display section, \
                    and turned the night light on so the screen is warmer tonight.";
        assert_eq!(pieces(line, PIECE_CHARS), [line]);
        let cut = pieces(line, 60);
        assert_eq!(cut[0], "I opened the settings page for you,");
        assert!(cut.len() >= 2);
        assert_eq!(cut.join(" "), line);
        for piece in &cut {
            assert!(piece.chars().count() >= MIN_PIECE_CHARS, "{piece:?}");
        }
    }

    #[test]
    fn the_first_words_come_in_a_short_piece_when_dendri_starts_talking() {
        let line = "Sure, I can do that for you right now and then tell you what I found.";
        let cut = pieces(line, FIRST_PIECE_CHARS);
        assert!(cut[0].chars().count() <= FIRST_PIECE_CHARS, "{cut:?}");
        assert_eq!(cut.join(" "), line);
    }

    #[test]
    fn a_line_without_marks_is_cut_at_spaces_and_never_mid_word() {
        let words = "word ".repeat(60);
        let cut = pieces(&words, FIRST_PIECE_CHARS);
        assert!(cut[0].chars().count() <= FIRST_PIECE_CHARS);
        assert!(cut[1].chars().count() <= SECOND_PIECE_CHARS);
        assert!(cut
            .iter()
            .all(|piece| piece.split(' ').all(|w| w == "word")));
        assert_eq!(cut.join(" "), words.trim());
        let one_word = "a".repeat(200);
        assert_eq!(
            pieces(&one_word, FIRST_PIECE_CHARS),
            std::slice::from_ref(&one_word)
        );
    }

    #[test]
    fn numbers_with_commas_are_not_cut() {
        let line = format!("{} 1,000,000 dollars were moved.", "Exactly ".repeat(7));
        assert!(pieces(&line, FIRST_PIECE_CHARS)
            .iter()
            .all(|piece| !piece.starts_with("000")));
    }

    #[test]
    fn a_stop_drops_every_waiting_line() {
        let mut queue = Queue::default();
        let line = queue.push(1.0);
        queue.push(1.0);
        queue.clear();
        queue.fill(line, Some(vec![1]));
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
