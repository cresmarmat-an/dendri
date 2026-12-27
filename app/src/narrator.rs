/*!
    Dendri reading its replies aloud. The settings, the rules that turn a written
    reply into speech, and when speech starts and stops all live here; the voice
    itself is `dendri_desktop::speaker`.

    Replies are spoken a sentence at a time as they stream in, so Dendri starts
    talking before the run ends. Code blocks, tables and links stay on screen
    only, and a long reply is cut short with a pointer to the rest.

    Speech never plays while the microphone is open for a request, so Dendri
    does not hear itself. Talking to Dendri, Esc twice, the stop shortcut and a
    new request all silence it at once.
*/

use std::time::{Duration, Instant};

use dendri_core::SettingsSection;
use dendri_desktop::speaker::{Delivery, Speaker};
use serde::{Deserialize, Serialize};

/// Said by the sample button in Settings.
const SAMPLE: &str = "Hello. This is how I'll sound when I answer you.";
/// Said before an action when its own words would not read well aloud.
const ASK_ON_SCREEN: &str = "May I go ahead? It's on screen.";
/// Longest action or problem said aloud in full; longer ones are left on screen.
const SPOKEN_LINE_CHARS: usize = 80;
/// How long a reply has to stop growing after a full stop for its last sentence to count as whole.
const RESTS_AFTER: Duration = Duration::from_millis(300);
/// What a bare web address is read as.
const LINK_WORDS: &str = "a link";
/// Month names for dates read aloud.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/** Whether Dendri reads out what it says, shows it, or both. Settings saved
when a choice that read out only answers to spoken requests existed speak
every answer now. */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakReplies {
    /// Voice and text.
    #[default]
    #[serde(alias = "after_voice")]
    Always,
    /// Text only.
    Never,
    /** Voice only: answers are spoken and their bubble stays hidden, unless
    part of the answer is not read out, such as code, a table or a link. */
    VoiceOnly,
}

/// Slowest and fastest speaking rate offered in Settings; 1.0 is normal.
pub const RATE_RANGE: std::ops::RangeInclusive<f32> = 0.6..=2.0;

/// How Dendri sounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechSettings {
    pub speak_replies: SpeakReplies,
    /// Voice id from the installed voices; empty uses Dendri's own voice, or Windows' default without it.
    pub voice: String,
    /// 1.0 is normal speed.
    pub rate: f32,
    /// 0.0 is silent, 1.0 is full volume.
    pub volume: f32,
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self {
            speak_replies: SpeakReplies::Always,
            voice: String::new(),
            rate: 1.0,
            volume: 1.0,
        }
    }
}

impl SettingsSection for SpeechSettings {
    const KEY: &'static str = "speech";
}

impl SpeechSettings {
    /// Whether Dendri reads out what it says.
    pub fn speaks(&self) -> bool {
        self.speak_replies != SpeakReplies::Never
    }

    /** Whether an answer can stay off screen: Dendri speaks only, and every
    part of `reply` is read out. */
    pub fn hides(&self, reply: &str) -> bool {
        self.speak_replies == SpeakReplies::VoiceOnly && reads_out_whole(reply)
    }

    fn delivery(&self) -> Delivery {
        Delivery {
            voice: self.voice.clone(),
            rate: f64::from(self.rate.clamp(*RATE_RANGE.start(), *RATE_RANGE.end())),
            volume: f64::from(self.volume.clamp(0.0, 1.0)),
        }
    }
}

/// Reads one run's reply aloud as it arrives.
pub struct Narrator {
    speaker: Speaker,
    /// Whether this run's reply is read out at all.
    active: bool,
    /// Sentences of this reply already handed to the speaker.
    sentences: usize,
    /// How long the reply was when it last grew, and when that was.
    grown: (usize, Instant),
}

impl Narrator {
    pub fn new() -> Self {
        Self {
            speaker: Speaker::start(),
            active: false,
            sentences: 0,
            grown: (0, Instant::now()),
        }
    }

    /** Loads the voice in the background when a request is likely to follow, as
    the prompt bar opens, so even an instant answer is not held up by it. */
    pub fn get_ready(&self, settings: &SpeechSettings) {
        if settings.speaks() {
            self.speaker.prepare(&settings.delivery());
        }
    }

    /** A new request: silences the last reply and decides whether this one is
    read out. A reply that will be read out gets the voice ready while the
    request runs, so the first sentence is not held up by loading it. */
    pub fn begin(&mut self, speaks: bool, settings: &SpeechSettings) {
        self.speaker.stop();
        if speaks {
            self.speaker.prepare(&settings.delivery());
        }
        self.active = speaks;
        self.sentences = 0;
        self.grown = (0, Instant::now());
    }

    /** Hands the speaker any sentences of `reply` it has not had yet. With
    `complete`, the last sentence counts even without a full stop. */
    pub fn follow(&mut self, reply: &str, complete: bool, settings: &SpeechSettings) {
        self.follow_at(Instant::now(), reply, complete, settings);
    }

    fn follow_at(&mut self, now: Instant, reply: &str, complete: bool, settings: &SpeechSettings) {
        if !self.active {
            return;
        }
        let (length, since) = self.grown;
        if reply.len() != length {
            if length == 0 {
                self.speaker.time_first_sound(now);
            }
            self.grown = (reply.len(), now);
        }
        /* A program can take a second or two to end after its last word. A reply
        that rests after a full stop is said without waiting for that. */
        let rests = reply.len() == length
            && now.duration_since(since) >= RESTS_AFTER
            && ends_a_sentence(reply);
        let sentences = spoken_sentences(reply, complete || rests);
        let delivery = settings.delivery();
        for sentence in sentences.iter().skip(self.sentences) {
            self.sentences += 1;
            self.speaker.say(sentence, &delivery);
        }
        if complete {
            // The whole reply has been handed over; later frames have nothing to add.
            self.active = false;
        }
    }

    /** Reads out one line outside the reply, such as a question before an
    action or why a run failed, unless Dendri only shows text. It waits behind
    whatever is already being said. */
    pub fn announce(&mut self, line: &str, settings: &SpeechSettings) {
        if settings.speaks() {
            self.speaker.say(line, &settings.delivery());
        }
    }

    /// Silences Dendri and reads no more of this reply.
    pub fn stop(&mut self) {
        self.active = false;
        self.speaker.stop();
    }

    /// Plays a short line in the chosen voice, for Settings.
    pub fn sample(&mut self, settings: &SpeechSettings) {
        self.stop();
        self.speaker.say(SAMPLE, &settings.delivery());
    }

    pub fn is_speaking(&self) -> bool {
        self.speaker.is_speaking()
    }

    /// True only while sound is playing, which is what the mascot's mouth follows.
    pub fn is_audible(&self) -> bool {
        self.speaker.is_audible()
    }
}

/// Whether `reply` ends in a full stop that is not part of a number, a list or an address.
fn ends_a_sentence(reply: &str) -> bool {
    let mut back = reply.chars().rev();
    matches!(back.next(), Some('.' | '!' | '?'))
        && back.next().is_some_and(|before| {
            before.is_alphabetic() || matches!(before, ')' | '"' | '\'' | '”' | '!' | '?')
        })
}

/** The question before an action, as Dendri says it. Short summaries are
asked in full; ones with codes, paths or coordinates point to the screen. */
pub fn spoken_question(summary: &str) -> String {
    let summary = summary.trim().trim_end_matches(['.', '?']);
    let readable = summary.chars().count() <= SPOKEN_LINE_CHARS
        && !summary.contains(['(', '`', '\\', '/', '{', '<', '|'])
        && summary.chars().any(char::is_alphabetic);
    if !readable {
        return ASK_ON_SCREEN.to_owned();
    }
    let mut chars = summary.chars();
    let lowered: String = chars
        .next()
        .map(|first| first.to_lowercase().chain(chars).collect())
        .unwrap_or_default();
    format!("May I {lowered}?")
}

/** What went wrong, as Dendri says it: the first sentence of the problem,
or a pointer to the screen when that is long or technical. */
pub fn spoken_problem(problem: &str) -> String {
    let mut first = Vec::new();
    split_sentences(&clean_line(problem.trim()), true, &mut first);
    match first.into_iter().next() {
        Some(sentence) if sentence.chars().count() <= SPOKEN_LINE_CHARS => sentence,
        _ => "Something went wrong. It's on screen.".to_owned(),
    }
}

/** Whether every part of `reply` is read out: nothing that stays on screen
only, such as code, a table or a link. */
fn reads_out_whole(reply: &str) -> bool {
    let screen_only = reply.lines().any(|line| {
        let line = line.trim();
        line.starts_with("```")
            || line.starts_with("~~~")
            || line.starts_with('|')
            || line.contains("http://")
            || line.contains("https://")
            || line.contains("](")
    });
    !screen_only
}

/** The sentences of `reply` worth saying out loud, in order. Only finished
sentences are returned until `complete`, so earlier sentences never change as
more text streams in. */
pub fn spoken_sentences(reply: &str, complete: bool) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut in_fence = false;
    let mut lines = reply.split_inclusive('\n').peekable();
    while let Some(raw) = lines.next() {
        let finished_line = raw.ends_with('\n') || complete;
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || is_unspoken_line(trimmed) {
            continue;
        }
        let spoken = clean_line(trimmed);
        let last_partial = !finished_line && lines.peek().is_none();
        split_sentences(&spoken, !last_partial, &mut sentences);
    }
    sentences
}

/// Lines that only make sense on screen: tables and dividers.
fn is_unspoken_line(line: &str) -> bool {
    line.is_empty()
        || line.starts_with('|')
        || (line.len() >= 3 && line.chars().all(|c| matches!(c, '-' | '*' | '_' | ' ')))
}

/// Splits at sentence ends; the tail counts only when `ends_here`.
fn split_sentences(text: &str, ends_here: bool, into: &mut Vec<String>) {
    let mut start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (position, &(index, character)) in chars.iter().enumerate() {
        if !matches!(character, '.' | '!' | '?') {
            continue;
        }
        let next = chars.get(position + 1).map(|&(_, next)| next);
        if next.is_some_and(char::is_whitespace) {
            push_sentence(&text[start..=index], into);
            start = index + character.len_utf8();
        }
    }
    if ends_here {
        push_sentence(&text[start..], into);
    }
}

fn push_sentence(text: &str, into: &mut Vec<String>) {
    let sentence = text.trim();
    if sentence.chars().any(char::is_alphanumeric) {
        into.push(sentence.to_owned());
    }
}

/// One line of markdown as it should sound: no markers, links read as their words.
fn clean_line(line: &str) -> String {
    let body = strip_markers(line);
    let linked = speak_links(body);
    let words: Vec<String> = linked
        .split_whitespace()
        .map(|word| {
            if word.starts_with("http://") || word.starts_with("https://") {
                LINK_WORDS.to_owned()
            } else if let Some(said) = spoken_date(word).or_else(|| spoken_path(word)) {
                said
            } else {
                word.replace("**", "")
                    .replace("__", "")
                    .replace(['`', '*'], "")
            }
        })
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

/** A date written as 2026-12-21, as people say it: "December 21st, 2026",
keeping any punctuation after it. */
fn spoken_date(word: &str) -> Option<String> {
    let trimmed = word.trim_end_matches(|c: char| !c.is_ascii_digit());
    let after = &word[trimmed.len()..];
    let mut parts = trimmed.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let year: u32 = year.parse().ok()?;
    let month: usize = month.parse().ok()?;
    let day: u32 = day.parse().ok()?;
    let name = MONTHS.get(month.checked_sub(1)?)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let suffix = match (day % 10, day % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    Some(format!("{name} {day}{suffix}, {year}{after}"))
}

/** A file or folder path, said as its last part: `C:\Users\me\report.pdf`
becomes "report.pdf", keeping any punctuation after it. */
fn spoken_path(word: &str) -> Option<String> {
    let body = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
    let after = &word[body.len()..];
    let separators = body.matches(['\\', '/']).count();
    let looks_like_path = body.contains('\\') || separators >= 2;
    if !looks_like_path {
        return None;
    }
    let last = body
        .split(['\\', '/'])
        .rev()
        .find(|part| !part.is_empty() && !part.ends_with(':'))?;
    Some(format!("{last}{after}"))
}

/// Drops heading, quote, list and checkbox markers at the start of a line.
fn strip_markers(line: &str) -> &str {
    let mut rest = line.trim_start_matches('#').trim_start();
    rest = rest.trim_start_matches('>').trim_start();
    for bullet in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(bullet) {
            rest = after.trim_start();
            break;
        }
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        let after = &rest[digits..];
        if let Some(item) = after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(") "))
        {
            rest = item.trim_start();
        }
    }
    for checkbox in ["[ ] ", "[x] ", "[X] "] {
        if let Some(after) = rest.strip_prefix(checkbox) {
            rest = after;
        }
    }
    rest
}

/// `[words](address)` becomes `words`, and `![alt](address)` disappears.
fn speak_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(link) = parse_link(&rest[open..]) else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        };
        let is_image = rest[..open].ends_with('!');
        let before = if is_image {
            &rest[..open - 1]
        } else {
            &rest[..open]
        };
        out.push_str(before);
        if !is_image {
            out.push_str(link.words);
        }
        rest = &rest[open + link.length..];
    }
    out.push_str(rest);
    out
}

struct Link<'a> {
    words: &'a str,
    /// Bytes from `[` through the closing `)`.
    length: usize,
}

fn parse_link(text: &str) -> Option<Link<'_>> {
    let close = text.find("](")?;
    let words = &text[1..close];
    if words.contains('[') {
        return None;
    }
    let end = text[close + 2..].find(')')?;
    Some(Link {
        words,
        length: close + 2 + end + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_wait_for_their_end_until_the_reply_is_complete() {
        let streaming = "Opening Notepad now. Typing your list";
        assert_eq!(
            spoken_sentences(streaming, false),
            vec!["Opening Notepad now."]
        );
        assert_eq!(
            spoken_sentences(streaming, true),
            vec!["Opening Notepad now.", "Typing your list"]
        );
    }

    #[test]
    fn earlier_sentences_never_change_as_text_streams_in() {
        let full = "Done. I saved it to Documents.\nAnything else?";
        let mut seen: Vec<String> = Vec::new();
        for end in 0..=full.len() {
            if !full.is_char_boundary(end) {
                continue;
            }
            let now = spoken_sentences(&full[..end], false);
            assert!(now.starts_with(&seen), "{now:?} dropped {seen:?}");
            seen = now;
        }
        assert_eq!(
            spoken_sentences(full, true),
            vec!["Done.", "I saved it to Documents.", "Anything else?"]
        );
    }

    #[test]
    fn code_tables_and_markers_stay_on_screen() {
        let reply = "## Result\n**Fixed** the `build` script.\n```rust\nfn main() {}\n```\n| a | b |\n|---|---|\n---\n- First item\n2. Second item\n> Quoted note\n";
        assert_eq!(
            spoken_sentences(reply, true),
            vec![
                "Result",
                "Fixed the build script.",
                "First item",
                "Second item",
                "Quoted note"
            ]
        );
    }

    #[test]
    fn links_are_read_as_their_words() {
        let reply =
            "See [the release page](https://example.com/r) or https://example.com. ![logo](x.png)";
        assert_eq!(
            spoken_sentences(reply, true),
            vec!["See the release page or a link"]
        );
        assert_eq!(speak_links("[broken (no link"), "[broken (no link");
    }

    #[test]
    fn an_unclosed_code_block_hides_what_follows() {
        assert_eq!(
            spoken_sentences("Here it is.\n```\nlet x = 1;\n", true),
            vec!["Here it is."]
        );
    }

    #[test]
    fn numbers_and_empty_replies_do_not_split_or_speak() {
        assert_eq!(
            spoken_sentences("It costs 3.50 dollars.", true),
            vec!["It costs 3.50 dollars."]
        );
        assert!(spoken_sentences("", true).is_empty());
        assert!(spoken_sentences("...\n\n", true).is_empty());
    }

    #[test]
    fn questions_and_problems_are_said_briefly() {
        assert_eq!(spoken_question("Open Notepad."), "May I open Notepad?");
        assert_eq!(
            spoken_question("Move the pointer to (40, 50)"),
            ASK_ON_SCREEN
        );
        assert_eq!(spoken_question("Run `cargo build`"), ASK_ON_SCREEN);
        assert_eq!(spoken_question(""), ASK_ON_SCREEN);
        assert_eq!(
            spoken_problem("Choose a model in Settings > Models first. Then try again."),
            "Choose a model in Settings > Models first."
        );
        assert_eq!(
            spoken_problem(&"x".repeat(200)),
            "Something went wrong. It's on screen."
        );
    }

    #[test]
    fn dates_and_paths_are_said_the_way_people_say_them() {
        assert_eq!(
            spoken_sentences("It's due 2026-12-21.", true),
            ["It's due December 21st, 2026."]
        );
        assert_eq!(spoken_date("2026-03-02"), Some("March 2nd, 2026".into()));
        assert_eq!(spoken_date("2026-13-02"), None);
        assert_eq!(spoken_date("12-21"), None);
        assert_eq!(
            spoken_sentences("I saved it to C:\\Users\\me\\Downloads\\report.pdf.", true),
            ["I saved it to report.pdf."]
        );
        assert_eq!(
            spoken_path("~/Documents/notes/todo.txt,"),
            Some("todo.txt,".into())
        );
        assert_eq!(
            spoken_path("and/or"),
            None,
            "one slash is a word, not a path"
        );
    }

    #[test]
    fn voice_only_hides_an_answer_only_when_all_of_it_is_read_out() {
        let mut settings = SpeechSettings::default();
        assert!(
            !settings.hides("Done. The window is open."),
            "voice and text shows answers"
        );
        settings.speak_replies = SpeakReplies::VoiceOnly;
        assert!(settings.speaks());
        assert!(settings.hides("Done. The window is open."));
        assert!(
            !settings.hides("Run this:\n```\ncargo build\n```"),
            "code stays on screen"
        );
        assert!(
            !settings.hides("| a | b |\n|---|---|"),
            "tables stay on screen"
        );
        assert!(
            !settings.hides("See [the docs](https://example.com)."),
            "links stay on screen"
        );
        let stored: SpeechSettings = toml::from_str("speak_replies = \"voice_only\"").unwrap();
        assert_eq!(stored.speak_replies, SpeakReplies::VoiceOnly);
    }

    #[test]
    fn who_hears_a_reply_follows_the_setting() {
        let mut settings = SpeechSettings::default();
        assert!(settings.speaks());
        settings.speak_replies = SpeakReplies::Never;
        assert!(!settings.speaks());
        // The old choice of speaking only after a spoken request now speaks every answer.
        let old: SpeechSettings = toml::from_str("speak_replies = \"after_voice\"").unwrap();
        assert_eq!(old.speak_replies, SpeakReplies::Always);
    }

    #[test]
    fn settings_round_trip_and_stay_in_range() {
        let settings = SpeechSettings::default();
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<SpeechSettings>(&text).unwrap(), settings);
        let wild = SpeechSettings {
            rate: 9.0,
            volume: -2.0,
            ..SpeechSettings::default()
        };
        assert_eq!(wild.delivery().rate, f64::from(*RATE_RANGE.end()));
        assert_eq!(wild.delivery().volume, 0.0);
    }

    #[test]
    fn the_last_sentence_is_said_once_the_reply_rests() {
        let settings = SpeechSettings::default();
        let mut narrator = Narrator::new();
        narrator.begin(true, &settings);
        let start = Instant::now();
        let mut said = |after_ms: u64, reply: &str| {
            let at = start + Duration::from_millis(after_ms);
            narrator.follow_at(at, reply, false, &settings);
            narrator.sentences
        };
        assert_eq!(said(0, "It's open."), 0, "more may follow at once");
        assert_eq!(said(200, "It's open."), 0);
        assert_eq!(said(310, "It's open."), 1);
        assert_eq!(said(320, "It's open. Anything"), 1);
        assert_eq!(said(900, "It's open. Anything"), 1, "no full stop yet");
        assert_eq!(said(950, "It's open. Anything else?"), 1);
        assert_eq!(said(1300, "It's open. Anything else?"), 2);
        for unfinished in ["Version 3.", "Wait..", "", "1."] {
            assert!(!ends_a_sentence(unfinished), "{unfinished}");
        }
    }

    #[test]
    fn a_long_reply_is_read_out_whole() {
        let settings = SpeechSettings::default();
        let mut narrator = Narrator::new();
        narrator.begin(true, &settings);
        let reply = "This sentence is about sixty characters long, give or take. ".repeat(80);
        narrator.follow(&reply, true, &settings);
        assert_eq!(narrator.sentences, 80, "no length limit cuts it short");
        narrator.begin(false, &settings);
        narrator.follow("Not read.", true, &settings);
        assert_eq!(narrator.sentences, 0);
    }
}
