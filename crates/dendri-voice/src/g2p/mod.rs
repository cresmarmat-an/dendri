/*!
    English text to the phonemes Dendri's voice model reads. Text is split into
    words, numbers and punctuation; each word is looked up in the dictionaries,
    worked out from a known word inside it, or sounded out; punctuation is kept
    so the model pauses where a reader would.
*/

mod accent;
mod guess;
mod lexicon;
mod numbers;
pub(crate) mod stress;

pub use accent::Accent;
use lexicon::Context;
pub use lexicon::Lexicon;

/// Punctuation the model hears, which also ends the influence of a word on the next.
const PAUSES: &str = ";:,.!?\u{2014}…";
/// Other marks the model knows, kept as they are.
const KEPT_MARKS: &str = "()“”";
/// Symbols said as words, which always stand apart from what they follow.
const SPOKEN_SYMBOLS: &str = "%&+@";
const APOSTROPHES: &str = "'\u{2018}\u{2019}";
/// How a dot inside a file or web name is said.
const DOT: &str = "dot";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Word,
    Number,
    Mark,
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    kind: Kind,
    /// A space follows in the text.
    space_after: bool,
    /// What joins this token to the next with no space: "-" in "well-known", "" in "iPhone".
    joined: Option<&'static str>,
    /// The currency sign written before a number.
    currency: Option<char>,
}

impl Token {
    fn new(text: String, kind: Kind) -> Self {
        Self {
            text,
            kind,
            space_after: false,
            joined: None,
            currency: None,
        }
    }
}

/// Turns text into phonemes.
pub struct Phonemizer {
    lexicon: Lexicon,
}

impl Phonemizer {
    pub fn new(lexicon: Lexicon) -> Self {
        Self { lexicon }
    }

    pub fn phonemize(&self, text: &str) -> String {
        let tokens = tokenize(text);
        let mut spoken = vec![String::new(); tokens.len()];
        let mut context = Context::default();
        let mut index = tokens.len();
        while index > 0 {
            // A run of joined tokens is said as one word.
            let end = index;
            let mut start = index - 1;
            while start > 0 && tokens[start - 1].joined.is_some() {
                start -= 1;
            }
            let group = self.group(&tokens, start..end, context);
            for (offset, phonemes) in group.into_iter().enumerate() {
                spoken[start + offset] = phonemes;
            }
            if let Some(first) = spoken[start..end]
                .iter()
                .find(|phonemes| !phonemes.is_empty())
            {
                context = next_context(first, context);
            }
            index = start;
        }
        join(&tokens, &spoken)
    }

    /** Phonemes for a run of joined tokens: the whole run when the dictionary
    knows it ("macOS"), otherwise each part, read from the last so each part
    hears what follows it. */
    fn group(
        &self,
        tokens: &[Token],
        span: std::ops::Range<usize>,
        context: Context,
    ) -> Vec<String> {
        let mut parts = vec![String::new(); span.len()];
        if span.len() > 1 {
            let whole: String = tokens[span.clone()]
                .iter()
                .map(|token| format!("{}{}", token.text, token.joined.unwrap_or_default()))
                .collect();
            if let Some(phonemes) = self.lexicon.word(&whole, context) {
                parts[0] = phonemes;
                return parts;
            }
        }
        let mut heard = context;
        for at in span.clone().rev() {
            let phonemes = self.token(tokens, at, heard);
            heard = next_context(&phonemes, heard);
            parts[at - span.start] = phonemes;
        }
        soften_compound(&tokens[span], parts)
    }

    fn token(&self, tokens: &[Token], at: usize, context: Context) -> String {
        let token = &tokens[at];
        match token.kind {
            Kind::Mark => token.text.clone(),
            Kind::Number => self
                .lexicon
                .number(&token.text, token.currency)
                .unwrap_or_default(),
            Kind::Word => {
                let article = token.text == "A"
                    && tokens.get(at + 1).is_some_and(|next| {
                        next.kind == Kind::Word && next.text.starts_with(char::is_lowercase)
                    });
                if article {
                    return "ɐ".to_owned();
                }
                self.lexicon
                    .word(&token.text, context)
                    .or_else(|| guess::guess(&self.lexicon, &token.text))
                    .unwrap_or_default()
            }
        }
    }
}

/// What the next word starts with, from its phonemes.
fn next_context(phonemes: &str, previous: Context) -> Context {
    let first = phonemes
        .chars()
        .find(|&c| stress::is_vowel(c) || stress::is_consonant(c) || PAUSES.contains(c));
    match first {
        Some(c) if PAUSES.contains(c) => Context { next_vowel: None },
        Some(c) => Context {
            next_vowel: Some(stress::is_vowel(c)),
        },
        None => previous,
    }
}

/** In a word made of joined parts, keeps the stress of the heaviest half and
softens the rest, so "well-known" is said as one word. */
fn soften_compound(tokens: &[Token], mut parts: Vec<String>) -> Vec<String> {
    let spoken: Vec<usize> = (0..parts.len())
        .filter(|&at| !parts[at].is_empty())
        .collect();
    if spoken.len() == 2 && tokens[spoken[0]].text.chars().count() == 1 {
        let second = spoken[1];
        parts[second] = stress::apply(&parts[second], Some(-0.5));
        return parts;
    }
    let stressed = spoken
        .iter()
        .filter(|&&at| parts[at].contains(stress::PRIMARY))
        .count();
    if spoken.len() < 2 || stressed <= spoken.len().div_ceil(2) {
        return parts;
    }
    let mut ranked: Vec<(bool, usize, usize)> = spoken
        .iter()
        .map(|&at| {
            (
                parts[at].contains(stress::PRIMARY),
                stress::weight(&parts[at]),
                at,
            )
        })
        .collect();
    ranked.sort();
    for &(_, _, at) in ranked.iter().take(spoken.len() / 2) {
        parts[at] = stress::apply(&parts[at], Some(-0.5));
    }
    parts
}

fn join(tokens: &[Token], spoken: &[String]) -> String {
    let mut out = String::new();
    for (token, phonemes) in tokens.iter().zip(spoken) {
        out.push_str(phonemes);
        if token.space_after && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
    }
    out.trim().to_owned()
}

/// Splits text into words, numbers and the punctuation the model hears.
fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens: Vec<Token> = Vec::new();
    let mut currency: Option<char> = None;
    let mut open_quote = true;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let after_space = at == 0 || chars[at - 1].is_whitespace();
        if c.is_whitespace() {
            mark_space(&mut tokens);
            at += 1;
        } else if c.is_alphabetic() {
            at = word(&chars, at, &mut tokens);
        } else if c.is_ascii_digit()
            || ((c == '-' || c == '.')
                && next.is_some_and(|n| n.is_ascii_digit())
                && (after_space || currency.is_some()))
        {
            let mut token;
            (token, at) = number(&chars, at);
            token.currency = currency.take();
            tokens.push(token);
        } else if lexicon_currency(c) && next.is_some_and(|n| n.is_ascii_digit()) {
            currency = Some(c);
            at += 1;
        } else if c == '.'
            && next.is_some_and(char::is_alphanumeric)
            && tokens
                .last()
                .is_some_and(|last| !last.space_after && last.kind != Kind::Mark)
        {
            // A dot inside a name, as in "dendri.exe" or "github.com", is said.
            mark_space(&mut tokens);
            let mut dot = Token::new(DOT.to_owned(), Kind::Word);
            dot.space_after = true;
            tokens.push(dot);
            at += 1;
        } else if c == '.' && next == Some('.') {
            while chars.get(at) == Some(&'.') {
                at += 1;
            }
            tokens.push(Token::new("…".to_owned(), Kind::Mark));
        } else if c == '-' || c == '–' || c == '\u{2014}' {
            let between_words = c == '-'
                && !after_space
                && next.is_some_and(char::is_alphanumeric)
                && tokens
                    .last()
                    .is_some_and(|last| !last.space_after && last.kind != Kind::Mark);
            if between_words {
                if let Some(last) = tokens.last_mut() {
                    last.joined = Some("-");
                }
            } else {
                tokens.push(Token::new("\u{2014}".to_owned(), Kind::Mark));
            }
            at += 1;
            while chars.get(at).is_some_and(|&d| d == '-') {
                at += 1;
            }
        } else if c == '"' {
            let quote = if open_quote { '“' } else { '”' };
            open_quote = !open_quote;
            tokens.push(Token::new(quote.to_string(), Kind::Mark));
            at += 1;
        } else if PAUSES.contains(c) || KEPT_MARKS.contains(c) {
            if c == '“' {
                open_quote = false;
            } else if c == '”' {
                open_quote = true;
            }
            tokens.push(Token::new(c.to_string(), Kind::Mark));
            at += 1;
        } else if SPOKEN_SYMBOLS.contains(c) {
            mark_space(&mut tokens);
            let mut symbol = Token::new(c.to_string(), Kind::Word);
            symbol.space_after = true;
            tokens.push(symbol);
            at += 1;
        } else {
            // Anything else, such as a slash, an asterisk or an emoji, only separates words.
            mark_space(&mut tokens);
            at += 1;
        }
    }
    tokens
}

fn lexicon_currency(c: char) -> bool {
    numbers::currency(c).is_some()
}

fn mark_space(tokens: &mut [Token]) {
    if let Some(last) = tokens.last_mut() {
        last.space_after = true;
    }
}

/** Reads a word from `start`, keeping apostrophes inside it ("don't") and after a
plural ("students'"). A lowercase letter followed by a capital starts a new
part joined to this one, as in "iPhone". Returns where the word ends. */
fn word(chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
    let mut at = start;
    let mut text = String::new();
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if c.is_alphabetic() {
            text.push(c);
            at += 1;
            if c.is_lowercase() && next.is_some_and(char::is_uppercase) {
                let mut part = Token::new(std::mem::take(&mut text), Kind::Word);
                part.joined = Some("");
                tokens.push(part);
            }
        } else if APOSTROPHES.contains(c)
            && next.is_some_and(char::is_alphabetic)
            && !text.is_empty()
        {
            text.push('\'');
            at += 1;
        } else if APOSTROPHES.contains(c)
            && text.ends_with('s')
            && !next.is_some_and(char::is_alphanumeric)
        {
            text.push('\'');
            at += 1;
            break;
        } else {
            break;
        }
    }
    if !text.is_empty() {
        tokens.push(Token::new(text, Kind::Word));
    }
    at
}

/// Reads a number from `start`, with its separators and a reading ending such as "th".
fn number(chars: &[char], start: usize) -> (Token, usize) {
    let mut at = start;
    let mut text = String::new();
    if matches!(chars[at], '-' | '.') {
        text.push(chars[at]);
        at += 1;
    }
    while at < chars.len() {
        let c = chars[at];
        let next_is_digit = chars.get(at + 1).is_some_and(char::is_ascii_digit);
        if c.is_ascii_digit() || (",.:".contains(c) && next_is_digit) {
            text.push(c);
            at += 1;
        } else {
            break;
        }
    }
    let mut ending = String::new();
    let mut end = at;
    while end < chars.len()
        && (chars[end].is_ascii_lowercase()
            || (ending.is_empty() && APOSTROPHES.contains(chars[end])))
    {
        ending.push(if APOSTROPHES.contains(chars[end]) {
            '\''
        } else {
            chars[end]
        });
        end += 1;
    }
    let reads_as_number =
        ["st", "nd", "rd", "th", "s", "'s", "ed", "'d", "ing"].contains(&ending.as_str());
    let at_word_end = !chars.get(end).is_some_and(|c| c.is_alphanumeric());
    if !ending.is_empty() && reads_as_number && at_word_end {
        text.push_str(&ending);
        at = end;
    }
    (Token::new(text, Kind::Number), at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<String> {
        tokenize(text).into_iter().map(|token| token.text).collect()
    }

    #[test]
    fn text_splits_into_words_numbers_and_marks() {
        assert_eq!(
            texts("Hi! I'm Dendri, it's 10:30."),
            ["Hi", "!", "I'm", "Dendri", ",", "it's", "10:30", "."]
        );
        assert_eq!(texts("the 3rd of $5.50"), ["the", "3rd", "of", "5.50"]);
        assert_eq!(texts("well-known iPhone"), ["well", "known", "i", "Phone"]);
        assert_eq!(
            texts("students' say \"hi\"... ok"),
            ["students'", "say", "“", "hi", "”", "…", "ok"]
        );
        assert_eq!(
            texts("and/or 50% -- done"),
            ["and", "or", "50", "%", "\u{2014}", "done"]
        );
        assert_eq!(
            texts("open dendri.exe."),
            ["open", "dendri", "dot", "exe", "."]
        );
    }

    #[test]
    fn money_keeps_its_sign() {
        let tokens = tokenize("costs $5");
        assert_eq!(tokens[1].currency, Some('$'));
    }

    #[test]
    fn joined_parts_are_marked() {
        let tokens = tokenize("well-known");
        assert_eq!(tokens[0].joined, Some("-"));
        assert_eq!(tokens[1].joined, None);
    }
}
