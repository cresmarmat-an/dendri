/*!
    Push-to-talk for the prompt bar: starts and ends listening sessions and
    turns what was heard into the draft. Each session is numbered, so words
    that arrive late from an earlier session never land in the draft.

    With acting while talking on, the first pause after a finished thought
    starts the run with what was said so far, and every later phrase is handed
    to that run, so Dendri plans and looks while the user is still speaking. A
    pause after words that trail off, such as "open Edge and", waits for the
    rest, so a breath mid-sentence does not send half a request. Actions wait until
    the user stops (see the executor), so nothing is done on half a sentence.

    Talking without a shortcut is opt-in. While it is on and nothing else is
    listening, a wake watch keeps the microphone open for the wake phrase only;
    hearing it starts a session that ends at the next pause, like letting go of
    the key. The mascot shows a mic badge the whole time the microphone is open.

    A spoken request can also be answered back and forth without the key (see
    the app): after Dendri speaks, a session opens for the next words, and
    while it works a session listens for "stop", "instead ..." or a yes or no.
    `spoken_command` reads those words.
*/

use std::sync::Arc;
use std::time::Duration;

use dendri_desktop::mic::MicMeter;
use dendri_desktop::speech::{
    self, Heard, HeardSink, Listener, Recognizer, VoiceProblem, WakeSink, WakeWatch,
};

use crate::events::{Notifier, UiEvent};
use crate::state::{Conversation, VoiceState};

/// How a follow-up reads when the last run ended before it heard everything.
const FOLLOW_UP: &str = "Following up on my last request:";
/// Below this peak the microphone counts as silent.
const SOUND_FLOOR: f32 = 0.02;
/// A session shorter than this, such as a stray tap on the mic, ends without a message.
const SHORTEST_TRY: Duration = Duration::from_millis(1200);
/** A held session ends when the key comes up; this silence only ends one that
was left running, such as after a click on the mic. */
const HELD_SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// How a listening session ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Talk {
    /// When the key comes up or the mic is clicked again.
    Held,
    /// At the first pause this long, after the wake phrase started it.
    HandsFree { pause: Duration },
    /** At the first pause this long, opened without a key for the user's next
    words; nothing said within `wait` ends it quietly. */
    Reply { pause: Duration, wait: Duration },
}

/** Last words that mean more is coming, in English and Filipino. A pause after
one of them is a breath, not the end of the request. */
const TRAILING_WORDS: [&str; 34] = [
    "and", "or", "but", "then", "so", "to", "the", "a", "an", "of", "in", "on", "at", "for",
    "with", "from", "into", "because", "if", "my", "your", "this", "that", "please", "also",
    "kung", "tapos", "para", "yung", "ang", "ng", "sa", "mga", "pero",
];

/// Words that stop Dendri when said on their own while it works.
const STOP_WORDS: [&str; 7] = [
    "stop",
    "stop it",
    "stop that",
    "cancel",
    "cancel that",
    "never mind",
    "nevermind",
];
/// Words that start a new request in place of the one under way, such as "instead, open Mail".
const INSTEAD_WORDS: [&str; 5] = [
    "instead",
    "actually",
    "no wait",
    "wait no",
    "change of plan",
];
/// Answers to Dendri's question before an action, in English and Filipino.
const YES_WORDS: [&str; 10] = [
    "yes",
    "yeah",
    "yep",
    "sure",
    "okay",
    "ok",
    "go ahead",
    "do it",
    "yes please",
    "oo",
];
const NO_WORDS: [&str; 7] = ["no", "nope", "don't", "dont", "no thanks", "deny", "hindi"];

/// What words said while Dendri works or asks mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    Stop,
    /// A new request to run in place of the current one.
    Instead(String),
    /// An answer to the question before an action.
    Answer(bool),
    /// More words for the request, handed on as they are.
    Words(String),
}

/** Reads words said to Dendri for a command: a stop, a new request instead,
or, when `asking`, a yes or no. Anything else is more of the request. */
pub fn spoken_command(words: &str, asking: bool) -> Spoken {
    let plain: String = words
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if STOP_WORDS.contains(&plain.as_str()) {
        return Spoken::Stop;
    }
    if asking && YES_WORDS.contains(&plain.as_str()) {
        return Spoken::Answer(true);
    }
    if asking && NO_WORDS.contains(&plain.as_str()) {
        return Spoken::Answer(false);
    }
    for lead in INSTEAD_WORDS {
        let Some(rest) = plain.strip_prefix(lead) else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with(' ') {
            continue;
        }
        // The new request keeps the user's own words and case after the lead.
        let skip = words
            .char_indices()
            .filter(|(_, c)| c.is_alphanumeric())
            .nth(lead.chars().filter(|c| c.is_alphanumeric()).count())
            .map_or(words.len(), |(index, _)| index);
        let request = words[skip..].trim_start_matches([',', ' ', '.']).trim();
        if !request.is_empty() {
            return Spoken::Instead(request.to_owned());
        }
    }
    Spoken::Words(words.to_owned())
}

/// The wake watch that is running, and what it listens for.
struct Wake {
    _watch: WakeWatch,
    id: u64,
    phrase: String,
}

pub struct Voice {
    notifier: Notifier,
    listener: Option<Listener>,
    session: u64,
    wake: Option<Wake>,
    wake_id: u64,
    /// The phrase whose watch failed; it is not tried again until the setting changes.
    wake_failed: Option<String>,
    /// What was typed before listening began; speech is added after it.
    typed: String,
    /// Settled words of this session already handed to a run.
    handed: String,
    /// Settled words offered to the app, kept until it says whether it used them.
    offered: Option<String>,
    /// The microphone's level while a session listens.
    meter: Option<MicMeter>,
    /// The loudest the microphone got this session, to tell silence from unclear words.
    loudest: f32,
    /// When this session started listening.
    started: Option<std::time::Instant>,
    /// When the user stopped the session, to log how long the last words took.
    stopped: Option<std::time::Instant>,
    /// Which recognizer the next session uses, from the user's settings.
    recognizer: Recognizer,
}

/// What the user wants voice to do, from their settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoicePolicy {
    /// Send as soon as listening ends, instead of leaving the words to edit.
    pub sends: bool,
    /// Start working at the first pause after a finished thought and hand later words to the run.
    pub act_while_talking: bool,
}

/// What the app should do after hearing something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterHeard {
    Nothing,
    /// The draft holds a request to send now.
    Send,
    /// Words for the run that is already going.
    Add(String),
}

impl Voice {
    pub fn new(notifier: Notifier) -> Self {
        Self {
            notifier,
            listener: None,
            session: 0,
            wake: None,
            wake_id: 0,
            wake_failed: None,
            typed: String::new(),
            handed: String::new(),
            offered: None,
            meter: None,
            loudest: 0.0,
            started: None,
            stopped: None,
            recognizer: Recognizer::default(),
        }
    }

    /// Sets the recognizer for the next session.
    pub fn use_recognizer(&mut self, recognizer: Recognizer) {
        self.recognizer = recognizer;
    }

    /** Reads the microphone's level for the listening indicator. Called every
    frame; the level is 0 while nothing listens. */
    pub fn sample_mic(&mut self, conversation: &mut Conversation) {
        let level = self.meter.as_ref().map_or(0.0, MicMeter::level);
        self.loudest = self.loudest.max(level);
        conversation.mic_level = level;
    }

    pub fn is_listening(&self) -> bool {
        self.listener.is_some()
    }

    /// Starts a session unless one is running. Words go after what is already typed.
    pub fn start(&mut self, conversation: &mut Conversation, talk: Talk) {
        // A new session now would drop the words still being made out.
        if self.listener.is_some() || conversation.voice.is_understanding() {
            return;
        }
        // One recognizer at a time: the wake watch rests while a session listens.
        self.wake = None;
        self.session += 1;
        let session = self.session;
        let notifier = self.notifier.clone();
        let sink: HeardSink =
            Arc::new(move |heard| notifier.send(UiEvent::Heard { session, heard }));
        self.typed = conversation.draft.trim_end().to_owned();
        self.handed.clear();
        self.offered = None;
        let (silence, first_words, hands_free) = match talk {
            Talk::Held => (HELD_SILENCE_LIMIT, Duration::ZERO, false),
            Talk::HandsFree { pause } => (pause, Duration::ZERO, true),
            Talk::Reply { pause, wait } => (pause, wait, true),
        };
        conversation.talking = false;
        self.listener = Some(Listener::start(sink, silence, first_words, self.recognizer));
        self.meter = Some(MicMeter::start());
        self.loudest = 0.0;
        self.started = Some(std::time::Instant::now());
        self.stopped = None;
        conversation.voice = VoiceState::Listening { hands_free };
    }

    /** Keeps the wake watch running while `phrase` is set and nothing else
    listens, and stops it otherwise. Called every frame. */
    pub fn keep_watch(&mut self, conversation: &mut Conversation, phrase: Option<&str>) {
        let Some(phrase) = phrase.map(str::trim).filter(|phrase| !phrase.is_empty()) else {
            self.wake = None;
            self.wake_failed = None;
            if conversation.voice == VoiceState::Waiting {
                conversation.voice = VoiceState::Off;
            }
            return;
        };
        if self.listener.is_some() || self.wake_failed.as_deref() == Some(phrase) {
            return;
        }
        // The microphone stays shut while a problem shows, since the badge is not drawn then.
        if matches!(conversation.voice, VoiceState::Problem(_)) {
            self.wake = None;
            return;
        }
        self.wake_failed = None;
        let current = self.wake.as_ref().is_some_and(|wake| wake.phrase == phrase);
        if !current {
            self.wake_id += 1;
            let id = self.wake_id;
            let notifier = self.notifier.clone();
            let sink: WakeSink =
                Arc::new(move |result| notifier.send(UiEvent::Woke { watch: id, result }));
            self.wake = Some(Wake {
                _watch: WakeWatch::start(vec![phrase.to_owned()], sink, self.recognizer),
                id,
                phrase: phrase.to_owned(),
            });
        }
        if conversation.voice == VoiceState::Off {
            conversation.voice = VoiceState::Waiting;
        }
    }

    /** Handles news from the wake watch. True means the phrase was heard and
    a hands-free session should start now. */
    pub fn woke(
        &mut self,
        watch: u64,
        result: Result<(), VoiceProblem>,
        conversation: &mut Conversation,
    ) -> bool {
        let Some(wake) = self.wake.as_ref().filter(|wake| wake.id == watch) else {
            return false;
        };
        match result {
            Ok(()) => self.listener.is_none(),
            Err(problem) => {
                self.wake_failed = Some(wake.phrase.clone());
                self.wake = None;
                conversation.voice = VoiceState::Problem(problem);
                false
            }
        }
    }

    /** Ends the session; the full text arrives as `Heard::Final`. Until then
    Dendri shows that it is making out the words. */
    pub fn finish(&mut self, conversation: &mut Conversation) {
        let Some(listener) = self.listener.take() else {
            return;
        };
        listener.finish();
        self.stopped = Some(std::time::Instant::now());
        conversation.mulling = false;
        conversation.talking = false;
        if let VoiceState::Listening { hands_free } = conversation.voice {
            conversation.voice = VoiceState::Understanding { hands_free };
        }
    }

    /** Drops the session without sending anything, for when the user stops
    Dendri mid-sentence. Words still on their way are ignored. */
    pub fn cancel(&mut self, conversation: &mut Conversation) {
        let listening = self.listener.take().is_some();
        if !listening && !conversation.voice.is_understanding() {
            return;
        }
        self.session += 1;
        self.offered = None;
        self.meter = None;
        conversation.mic_level = 0.0;
        conversation.mulling = false;
        conversation.talking = false;
        conversation.overhearing = false;
        if conversation.voice.is_listening() || conversation.voice.is_understanding() {
            conversation.voice = VoiceState::Off;
        }
    }

    /** Says whether the words from the last `Send` or `Add` reached a run. Used
    words are never offered again; unused ones stay in the draft. */
    pub fn handed(&mut self, used: bool) {
        let Some(offered) = self.offered.take() else {
            return;
        };
        if used {
            self.handed = offered;
            self.typed.clear();
        }
    }

    /// Keeps `words` ahead of whatever is said next in this session.
    pub fn keep(&mut self, words: &str) {
        self.typed = append(&self.typed, words);
    }

    /// Applies words from a session to the draft and says what to do with them.
    pub fn hear(
        &mut self,
        session: u64,
        heard: Heard,
        conversation: &mut Conversation,
        policy: VoicePolicy,
    ) -> AfterHeard {
        if session != self.session {
            return AfterHeard::Nothing;
        }
        match heard {
            Heard::Partial(words) => {
                conversation.draft = self.unsent(&words);
                AfterHeard::Nothing
            }
            Heard::Settled(words) => {
                conversation.draft = self.unsent(&words);
                if conversation.draft.is_empty() {
                    return AfterHeard::Nothing;
                }
                if !policy.act_while_talking {
                    AfterHeard::Nothing
                } else if conversation.is_running() {
                    self.offer(words, AfterHeard::Add(conversation.draft.clone()))
                } else if policy.sends && !trails_off(&conversation.draft) {
                    self.offer(words, AfterHeard::Send)
                } else {
                    AfterHeard::Nothing
                }
            }
            Heard::Busy(busy) => {
                conversation.mulling = busy && conversation.voice.is_listening();
                AfterHeard::Nothing
            }
            Heard::Talking(talking) => {
                conversation.talking = talking && conversation.voice.is_listening();
                AfterHeard::Nothing
            }
            Heard::Final(words) => {
                self.listener = None;
                let meter = self.meter.take();
                // A hands-free session just heard the wake phrase, so the microphone works.
                let held = matches!(
                    conversation.voice,
                    VoiceState::Listening { hands_free: false }
                        | VoiceState::Understanding { hands_free: false }
                );
                conversation.voice = VoiceState::Off;
                conversation.mic_level = 0.0;
                conversation.mulling = false;
                conversation.talking = false;
                conversation.overhearing = false;
                if let Some(stopped) = self.stopped.take() {
                    tracing::info!(
                        elapsed_ms = stopped.elapsed().as_millis(),
                        "the last words arrived after listening stopped"
                    );
                }
                let rest = self.unsent(&words);
                if rest.is_empty() {
                    conversation.draft.clear();
                    // Nothing heard at all says why, instead of quietly doing nothing.
                    let tried = self
                        .started
                        .is_some_and(|started| started.elapsed() >= SHORTEST_TRY);
                    if held && tried && words.trim().is_empty() && self.handed.is_empty() {
                        let problem = self.why_nothing(meter.as_ref());
                        tracing::warn!(problem = %problem.message(), "listening heard no words");
                        conversation.voice = VoiceState::Problem(problem);
                    }
                    return AfterHeard::Nothing;
                }
                if conversation.is_running() {
                    conversation.draft = rest.clone();
                    if !policy.act_while_talking {
                        return AfterHeard::Nothing;
                    }
                    return self.offer(words, AfterHeard::Add(rest));
                }
                conversation.draft = if self.handed.is_empty() {
                    rest
                } else {
                    follow_up(&rest)
                };
                if policy.sends {
                    self.offer(words, AfterHeard::Send)
                } else {
                    AfterHeard::Nothing
                }
            }
            Heard::Failed(problem) => {
                self.listener = None;
                self.meter = None;
                conversation.mic_level = 0.0;
                conversation.mulling = false;
                conversation.talking = false;
                conversation.overhearing = false;
                tracing::warn!(problem = %problem.message(), "listening stopped");
                conversation.draft.clone_from(&self.typed);
                conversation.voice = VoiceState::Problem(problem);
                AfterHeard::Nothing
            }
        }
    }

    /// Why a session heard nothing: a silent microphone, or sound with no words in it.
    fn why_nothing(&self, meter: Option<&MicMeter>) -> VoiceProblem {
        if self.loudest >= SOUND_FLOOR {
            let windows = self.recognizer == Recognizer::Windows || !speech::dendri_can_hear();
            return VoiceProblem::NoWords { windows };
        }
        match meter.and_then(MicMeter::device) {
            Some(Err(_)) => VoiceProblem::MicrophoneBlocked,
            Some(Ok(name)) => VoiceProblem::NoSound { microphone: name },
            None => VoiceProblem::NoSound {
                microphone: "your microphone".to_owned(),
            },
        }
    }

    fn offer(&mut self, settled: String, after: AfterHeard) -> AfterHeard {
        self.offered = Some(settled);
        after
    }

    /// What was typed plus the words of `heard` no run has been given yet.
    fn unsent(&self, heard: &str) -> String {
        append(&self.typed, &not_yet_handed(&self.handed, heard))
    }
}

/** Whether words stop mid-thought: they end on a comma, a dash or dots, or on
a word such as "and" that needs more after it. The recognizer usually ends a
finished thought with a full stop, so the words have to end on one, a
question mark or an exclamation mark to count as finished. */
fn trails_off(words: &str) -> bool {
    let words = words.trim();
    if !words.ends_with(['.', '?', '!']) || words.ends_with("..") || words.ends_with('\u{2026}') {
        return true;
    }
    let last = words
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    TRAILING_WORDS.contains(&last.as_str())
}

/// A request that continues one an earlier run already started on.
pub fn follow_up(words: &str) -> String {
    format!("{FOLLOW_UP} {}", words.trim())
}

/** The part of `heard` after the words already handed over. Settled phrases
only grow, so the handed words are normally a prefix; when recognition rewrote
them anyway, everything heard is new. */
fn not_yet_handed(handed: &str, heard: &str) -> String {
    let heard = heard.trim();
    if handed.is_empty() {
        return heard.to_owned();
    }
    heard
        .strip_prefix(handed.trim())
        .map_or_else(|| heard.to_owned(), |rest| rest.trim().to_owned())
}

/// `typed` followed by `words`, with one space between when both have text.
fn append(typed: &str, words: &str) -> String {
    let words = words.trim();
    match (typed.is_empty(), words.is_empty()) {
        (true, _) => words.to_owned(),
        (false, true) => typed.to_owned(),
        (false, false) => format!("{typed} {words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: VoicePolicy = VoicePolicy {
        sends: true,
        act_while_talking: true,
    };

    fn running() -> Conversation {
        let mut conversation = Conversation::default();
        conversation.begin(tokio_util::sync::CancellationToken::new());
        conversation
    }

    #[test]
    fn the_first_pause_starts_the_run_with_what_was_said() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "please".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        let after = voice.hear(
            session,
            Heard::Settled("open notepad.".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "please open notepad.");
        voice.handed(true);
        conversation.begin(tokio_util::sync::CancellationToken::new());
        conversation.draft.clear();
        voice.hear(
            session,
            Heard::Partial("open notepad. and wri".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(
            conversation.draft, "and wri",
            "only words the run lacks show"
        );
        let after = voice.hear(
            session,
            Heard::Settled("open notepad. and write hello".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Add("and write hello".into()));
        voice.handed(true);
        let after = voice.hear(
            session,
            Heard::Final("open notepad. and write hello".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Nothing, "nothing new to hand over");
        assert!(conversation.draft.is_empty());
    }

    #[test]
    fn a_pause_after_words_that_trail_off_waits_for_the_rest() {
        assert!(trails_off("open Edge and"));
        assert!(trails_off("open Edge, and."));
        assert!(trails_off("buksan mo ang"));
        assert!(trails_off("open Edge,"));
        assert!(trails_off("open Edge..."));
        assert!(!trails_off("Open Edge."));
        assert!(!trails_off("What time is it?"));
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        let after = voice.hear(
            session,
            Heard::Settled("Open Edge and".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Nothing);
        let after = voice.hear(
            session,
            Heard::Settled("Open Edge and search for the weather.".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "Open Edge and search for the weather.");
    }

    #[test]
    fn words_after_the_run_ended_follow_up_on_it() {
        let mut voice = voice();
        let mut conversation = running();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Settled("close the tab".into()),
            &mut conversation,
            POLICY,
        );
        voice.handed(true);
        conversation.finish(Ok("done".into()));
        let after = voice.hear(
            session,
            Heard::Final("close the tab then the window".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, follow_up("then the window"));
    }

    #[test]
    fn without_acting_while_talking_nothing_starts_early() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        let calm = VoicePolicy {
            act_while_talking: false,
            ..POLICY
        };
        let after = voice.hear(
            session,
            Heard::Settled("open notepad".into()),
            &mut conversation,
            calm,
        );
        assert_eq!(after, AfterHeard::Nothing);
        assert_eq!(conversation.draft, "open notepad");
    }

    #[test]
    fn unused_words_are_offered_again() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Settled("open notepad".into()),
            &mut conversation,
            POLICY,
        );
        voice.handed(false);
        let after = voice.hear(
            session,
            Heard::Final("open notepad now".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "open notepad now");
    }

    #[test]
    fn rewritten_words_count_as_all_new() {
        assert_eq!(
            not_yet_handed("open note pad", "open notepad"),
            "open notepad"
        );
        assert_eq!(not_yet_handed("", " hi "), "hi");
        assert_eq!(not_yet_handed("a b", "a b c"), "c");
    }

    fn voice() -> Voice {
        let (notifier, _events) = Notifier::new(egui::Context::default());
        let mut voice = Voice::new(notifier);
        /* Off Windows the Windows recognizer answers Unsupported at once, so these
        tests never load Whisper on a thread that the test process can end under. */
        if cfg!(not(windows)) {
            voice.use_recognizer(Recognizer::Windows);
        }
        voice
    }

    /// A held session that has listened long enough to count as a real try.
    fn tried_for_a_while(voice: &mut Voice, conversation: &mut Conversation) -> u64 {
        voice.start(conversation, Talk::Held);
        voice.meter = None;
        voice.started = std::time::Instant::now().checked_sub(SHORTEST_TRY * 2);
        voice.session
    }

    #[test]
    fn hearing_nothing_after_a_real_try_says_why() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        let session = tried_for_a_while(&mut voice, &mut conversation);
        let after = voice.hear(session, Heard::Final(" ".into()), &mut conversation, POLICY);
        assert_eq!(after, AfterHeard::Nothing);
        assert_eq!(
            conversation.voice,
            VoiceState::Problem(VoiceProblem::NoSound {
                microphone: "your microphone".into()
            })
        );
        assert_eq!(conversation.mic_level, 0.0);
    }

    #[test]
    fn sound_without_words_is_told_apart_from_silence() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        let session = tried_for_a_while(&mut voice, &mut conversation);
        voice.loudest = SOUND_FLOOR * 3.0;
        voice.hear(
            session,
            Heard::Final(String::new()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(
            conversation.voice,
            VoiceState::Problem(VoiceProblem::NoWords {
                windows: voice.recognizer == Recognizer::Windows || !speech::dendri_can_hear()
            })
        );
    }

    #[test]
    fn a_stray_tap_or_a_hands_free_session_ends_quietly() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Final(String::new()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(
            conversation.voice,
            VoiceState::Off,
            "a tap shorter than a real try"
        );

        voice.start(&mut conversation, PAUSE);
        voice.started = std::time::Instant::now().checked_sub(SHORTEST_TRY * 2);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Final(String::new()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(
            conversation.voice,
            VoiceState::Off,
            "the wake phrase proved the microphone"
        );
    }

    #[test]
    fn final_words_join_the_draft_and_ask_to_send() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "please".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        let heard = Heard::Final("open notepad".into());
        let after = voice.hear(session, heard, &mut conversation, POLICY);
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "please open notepad");
        assert_eq!(conversation.voice, VoiceState::Off);
        assert!(!voice.is_listening());
    }

    #[test]
    fn words_from_an_old_session_are_ignored() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let old = voice.session;
        voice.cancel(&mut conversation);
        voice.start(&mut conversation, Talk::Held);
        let after = voice.hear(old, Heard::Final("stale".into()), &mut conversation, POLICY);
        assert_eq!(after, AfterHeard::Nothing);
        assert!(conversation.draft.is_empty());
        assert_eq!(
            conversation.voice,
            VoiceState::Listening { hands_free: false }
        );
    }

    #[test]
    fn spoken_commands_stop_redirect_and_answer() {
        assert_eq!(spoken_command("Stop.", false), Spoken::Stop);
        assert_eq!(spoken_command("never mind", true), Spoken::Stop);
        assert_eq!(
            spoken_command("Instead, open Mail.", false),
            Spoken::Instead("open Mail.".into())
        );
        assert_eq!(
            spoken_command("actually close Notepad", false),
            Spoken::Instead("close Notepad".into())
        );
        // A lead word that only starts another word is part of the request.
        assert_eq!(
            spoken_command("Actualize the plan", false),
            Spoken::Words("Actualize the plan".into())
        );
        assert_eq!(spoken_command("Yes!", true), Spoken::Answer(true));
        assert_eq!(spoken_command("hindi", true), Spoken::Answer(false));
        // Without a question waiting, a yes is just more of the request.
        assert_eq!(spoken_command("yes", false), Spoken::Words("yes".into()));
        assert_eq!(
            spoken_command("stop the music", false),
            Spoken::Words("stop the music".into())
        );
        assert_eq!(
            spoken_command("instead", false),
            Spoken::Words("instead".into())
        );
    }

    #[test]
    fn talking_shows_only_while_listening() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(session, Heard::Talking(true), &mut conversation, POLICY);
        assert!(conversation.talking);
        voice.finish(&mut conversation);
        assert!(!conversation.talking);
        voice.hear(session, Heard::Talking(true), &mut conversation, POLICY);
        assert!(!conversation.talking, "not listening any more");
    }

    #[test]
    fn finishing_shows_dendri_making_out_the_words() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.finish(&mut conversation);
        assert_eq!(
            conversation.voice,
            VoiceState::Understanding { hands_free: false }
        );
        // Starting again now would lose the words on their way.
        voice.start(&mut conversation, Talk::Held);
        assert_eq!(voice.session, session);
        let heard = Heard::Final("open notepad".into());
        let after = voice.hear(session, heard, &mut conversation, POLICY);
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "open notepad");
        assert_eq!(conversation.voice, VoiceState::Off);
    }

    #[test]
    fn stopping_while_making_out_words_drops_them() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.finish(&mut conversation);
        voice.cancel(&mut conversation);
        assert_eq!(conversation.voice, VoiceState::Off);
        let heard = Heard::Final("open notepad".into());
        let after = voice.hear(session, heard, &mut conversation, POLICY);
        assert_eq!(after, AfterHeard::Nothing);
        assert!(conversation.draft.is_empty());
    }

    #[test]
    fn busy_shows_only_while_listening() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(session, Heard::Busy(true), &mut conversation, POLICY);
        assert!(conversation.mulling);
        voice.hear(session, Heard::Busy(false), &mut conversation, POLICY);
        assert!(!conversation.mulling);
        voice.hear(session, Heard::Busy(true), &mut conversation, POLICY);
        voice.finish(&mut conversation);
        assert!(!conversation.mulling, "the thinking look takes over");
        voice.hear(session, Heard::Busy(true), &mut conversation, POLICY);
        assert!(!conversation.mulling);
    }

    const PAUSE: Talk = Talk::HandsFree {
        pause: Duration::from_secs(2),
    };

    #[test]
    fn the_wake_phrase_starts_a_session_that_a_pause_ends() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.keep_watch(&mut conversation, Some(" Hey Dendri "));
        assert_eq!(conversation.voice, VoiceState::Waiting);
        let first = voice.wake_id;
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert_eq!(voice.wake_id, first, "the same phrase keeps its watch");

        assert!(voice.woke(first, Ok(()), &mut conversation));
        voice.start(&mut conversation, PAUSE);
        assert_eq!(
            conversation.voice,
            VoiceState::Listening { hands_free: true }
        );
        assert!(
            voice.wake.is_none(),
            "the watch rests while a session listens"
        );
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert!(voice.wake.is_none());

        let session = voice.session;
        voice.hear(
            session,
            Heard::Final(String::new()),
            &mut conversation,
            POLICY,
        );
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert_eq!(conversation.voice, VoiceState::Waiting);
        assert!(voice.wake_id > first);
        assert!(
            !voice.woke(first, Ok(()), &mut conversation),
            "an old watch is ignored"
        );
    }

    #[test]
    fn a_failed_watch_waits_for_the_setting_to_change() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        let id = voice.wake_id;
        let problem = VoiceProblem::MicrophoneBlocked;
        assert!(!voice.woke(id, Err(problem.clone()), &mut conversation));
        assert_eq!(conversation.voice, VoiceState::Problem(problem));
        conversation.voice = VoiceState::Off;
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert!(voice.wake.is_none(), "the same phrase is not retried");
        assert_eq!(conversation.voice, VoiceState::Off);

        voice.keep_watch(&mut conversation, None);
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert!(voice.wake.is_some(), "turning it off and on tries again");
        assert_eq!(conversation.voice, VoiceState::Waiting);

        conversation.voice = VoiceState::Problem(VoiceProblem::SpeechSettingOff);
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        assert!(voice.wake.is_none(), "no open microphone without its badge");
    }

    #[test]
    fn turning_hands_free_off_closes_the_microphone() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.keep_watch(&mut conversation, Some("Hey Dendri"));
        voice.keep_watch(&mut conversation, Some("   "));
        assert!(voice.wake.is_none());
        assert_eq!(conversation.voice, VoiceState::Off);
        assert!(!conversation.voice.mic_open());
    }

    #[test]
    fn a_failure_restores_the_typed_draft_and_shows_the_problem() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "typed".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation, Talk::Held);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Partial("half".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(conversation.draft, "typed half");
        let problem = dendri_desktop::speech::VoiceProblem::MicrophoneBlocked;
        voice.hear(
            session,
            Heard::Failed(problem.clone()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(conversation.draft, "typed");
        assert_eq!(conversation.voice, VoiceState::Problem(problem));
    }

    #[test]
    fn words_follow_what_was_typed() {
        assert_eq!(
            append("open", "the downloads folder"),
            "open the downloads folder"
        );
    }

    #[test]
    fn empty_sides_add_no_space() {
        assert_eq!(append("", " hello "), "hello");
        assert_eq!(append("typed", "  "), "typed");
        assert_eq!(append("", ""), "");
    }
}
