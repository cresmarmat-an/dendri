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

use dendri_core::SettingsSection;
use dendri_desktop::speaker::{Delivery, Speaker};
use serde::{Deserialize, Serialize};

/// Said once when a reply is longer than the user wants to hear.
const CUT_SHORT: &str = "The rest is on screen.";
/// Said by the sample button in Settings.
const SAMPLE: &str = "Hello. This is how I'll sound when I answer you.";
/// What a bare web address is read as.
const LINK_WORDS: &str = "a link";

/// When Dendri reads its replies aloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakReplies {
    #[default]
    Always,
    /// Only replies to something said out loud.
    AfterVoice,
    Never,
}

/// Slowest and fastest speaking rate offered in Settings; 1.0 is normal.
pub const RATE_RANGE: std::ops::RangeInclusive<f32> = 0.6..=2.0;
/// Shortest and longest reply, in characters, read out before the rest is left on screen.
pub const LIMIT_RANGE: std::ops::RangeInclusive<usize> = 120..=4000;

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
    /// Characters of a reply read out before the rest is left on screen.
    pub spoken_limit_chars: usize,
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self {
            speak_replies: SpeakReplies::Always,
            voice: String::new(),
            rate: 1.0,
            volume: 1.0,
            spoken_limit_chars: 600,
        }
    }
}

impl SettingsSection for SpeechSettings {
    const KEY: &'static str = "speech";
}

impl SpeechSettings {
    /// Whether a reply to this request is read out.
    pub fn speaks(&self, by_voice: bool) -> bool {
        match self.speak_replies {
            SpeakReplies::Always => true,
            SpeakReplies::AfterVoice => by_voice,
            SpeakReplies::Never => false,
        }
    }

    fn delivery(&self) -> Delivery {
        Delivery {
            voice: self.voice.clone(),
            rate: f64::from(self.rate.clamp(*RATE_RANGE.start(), *RATE_RANGE.end())),
            volume: f64::from(self.volume.clamp(0.0, 1.0)),
        }
    }

    fn limit(&self) -> usize {
        self.spoken_limit_chars
            .clamp(*LIMIT_RANGE.start(), *LIMIT_RANGE.end())
    }
}

/// Reads one run's reply aloud as it arrives.
pub struct Narrator {
    speaker: Speaker,
    /// Whether this run's reply is read out at all.
    active: bool,
    /// Sentences of this reply already handed to the speaker.
    sentences: usize,
    /// Characters of this reply already handed to the speaker.
    chars: usize,
}

impl Narrator {
    pub fn new() -> Self {
        Self {
            speaker: Speaker::start(),
            active: false,
            sentences: 0,
            chars: 0,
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
        self.chars = 0;
    }

    /** Hands the speaker any sentences of `reply` it has not had yet. With
    `complete`, the last sentence counts even without a full stop. */
    pub fn follow(&mut self, reply: &str, complete: bool, settings: &SpeechSettings) {
        if !self.active {
            return;
        }
        let sentences = spoken_sentences(reply, complete);
        let delivery = settings.delivery();
        let limit = settings.limit();
        for sentence in sentences.iter().skip(self.sentences) {
            self.sentences += 1;
            let length = sentence.chars().count();
            if self.chars > 0 && self.chars + length > limit {
                self.speaker.say(CUT_SHORT, &delivery);
                self.active = false;
                return;
            }
            self.chars += length;
            self.speaker.say(sentence, &delivery);
        }
        if complete {
            // The whole reply has been handed over; later frames have nothing to add.
            self.active = false;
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
    fn who_hears_a_reply_follows_the_setting() {
        let mut settings = SpeechSettings::default();
        assert!(settings.speaks(false));
        settings.speak_replies = SpeakReplies::AfterVoice;
        assert!(settings.speaks(true));
        assert!(!settings.speaks(false));
        settings.speak_replies = SpeakReplies::Never;
        assert!(!settings.speaks(true));
    }

    #[test]
    fn settings_round_trip_and_stay_in_range() {
        let settings = SpeechSettings::default();
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<SpeechSettings>(&text).unwrap(), settings);
        let wild = SpeechSettings {
            rate: 9.0,
            volume: -2.0,
            spoken_limit_chars: 0,
            ..SpeechSettings::default()
        };
        assert_eq!(wild.delivery().rate, f64::from(*RATE_RANGE.end()));
        assert_eq!(wild.delivery().volume, 0.0);
        assert_eq!(wild.limit(), *LIMIT_RANGE.start());
    }

    #[test]
    fn a_long_reply_is_cut_short_once() {
        let settings = SpeechSettings {
            spoken_limit_chars: *LIMIT_RANGE.start(),
            ..SpeechSettings::default()
        };
        let mut narrator = Narrator::new();
        narrator.begin(true, &SpeechSettings::default());
        let reply = "This sentence is about sixty characters long, give or take. ".repeat(6);
        narrator.follow(&reply, false, &settings);
        assert!(
            !narrator.active,
            "the reply went past the limit but kept going"
        );
        assert!(narrator.chars <= *LIMIT_RANGE.start());
        assert!(narrator.sentences < 6);
        narrator.begin(false, &SpeechSettings::default());
        narrator.follow("Not read.", true, &settings);
        assert_eq!(narrator.sentences, 0);
    }
}
