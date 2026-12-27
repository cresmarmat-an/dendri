/*!
    Word lookup in the pronunciation dictionaries, with the rules for plurals,
    past tenses, "-ing" forms, capitals, numbers and the small words whose sound
    depends on the next word. This follows the misaki G2P the voice model was
    trained with (Apache-2.0), without its part-of-speech tagger.
*/

use std::collections::HashMap;

use serde_json::Value;

use super::accent::Accent;
use super::numbers;
use super::stress::{self, PRIMARY, SECONDARY};
use crate::VoiceError;

/// Stress for a Capitalized word and for an ALL CAPS word.
const CAPITAL_STRESS: (f32, f32) = (0.5, 2.0);
/// Symbols read as words.
const SYMBOLS: [(&str, &str); 4] = [("%", "percent"), ("&", "and"), ("+", "plus"), ("@", "at")];
/// Characters a dictionary word may hold.
const WORD_CHARS: &str = "'-";
/// Endings that leave a number a number: "3rd", "1990s", "2000's".
const NUMBER_SUFFIXES: [&str; 9] = ["ing", "'d", "ed", "'s", "st", "nd", "rd", "th", "s"];
const ORDINAL_SUFFIXES: [&str; 4] = ["st", "nd", "rd", "th"];
/// Phonemes whose last sound makes "-ed" a "t" and "-s" an "s".
const VOICELESS_ED: &str = "pkfθʃsʧ";
const VOICELESS_S: &str = "ptkfθ";
const SIBILANTS: &str = "szʃʒʧʤ";
/// Sounds before which an American "t" turns into a flap.
const FLAP_BEFORE: &str = "AIOWYiuæɑəɛɪɹʊʌ";

/// What the next word starts with, which changes "the", "to" and "a".
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Context {
    /// Some(true) before a vowel sound, Some(false) before a consonant, None at a pause.
    pub next_vowel: Option<bool>,
}

/// One dictionary entry: one pronunciation, or one per use with a default.
#[derive(Debug, Clone)]
enum Entry {
    Plain(String),
    Tagged {
        default: Option<String>,
        /// How the word sounds stressed at the end of a phrase.
        at_pause: Option<Option<String>>,
        /** How the word sounds as a noun, which is how an ALL CAPS word is read;
        a missing sound means it is spelled out, as "OS" is. */
        noun: Option<Option<String>>,
    },
}

pub struct Lexicon {
    accent: Accent,
    gold: HashMap<String, Entry>,
    silver: HashMap<String, Entry>,
}

/// A word's phonemes, when the dictionaries or rules know it.
pub type Found = Option<String>;

impl Lexicon {
    pub fn from_json(accent: Accent, gold: &str, silver: &str) -> Result<Self, VoiceError> {
        Ok(Self {
            accent,
            gold: grow(read(gold)?),
            silver: grow(read(silver)?),
        })
    }

    pub fn accent(&self) -> Accent {
        self.accent
    }

    /// The phonemes for one word, or None when the dictionaries and rules have nothing.
    pub fn word(&self, word: &str, context: Context) -> Found {
        let word = word.replace(['\u{2018}', '\u{2019}'], "'");
        let stress = if word == word.to_lowercase() {
            None
        } else if word == word.to_uppercase() {
            Some(CAPITAL_STRESS.1)
        } else {
            Some(CAPITAL_STRESS.0)
        };
        if let Some(found) = self.get_word(&word, stress, context) {
            return Some(found);
        }
        if is_number(&word) {
            return self.number(&word, None);
        }
        if !word
            .chars()
            .all(|c| c.is_ascii_alphabetic() || WORD_CHARS.contains(c))
        {
            return None;
        }
        let rest_lower = word.chars().skip(1).collect::<String>()
            == word.chars().skip(1).collect::<String>().to_lowercase();
        if word != word.to_lowercase() && (word == word.to_uppercase() || rest_lower) {
            return self.get_word(&word.to_lowercase(), stress, context);
        }
        None
    }

    /// Spells a word letter by letter, as for an acronym.
    pub fn spell(&self, word: &str) -> Found {
        let mut letters = String::new();
        for c in word.chars().filter(|c| c.is_alphabetic()) {
            let entry = self.gold.get(&c.to_uppercase().to_string())?;
            letters.push_str(plain(entry)?);
        }
        if letters.is_empty() {
            return None;
        }
        let softened = stress::apply(&letters, Some(0.0));
        Some(match softened.rsplit_once(SECONDARY) {
            Some((head, tail)) => format!("{head}{PRIMARY}{tail}"),
            None => softened,
        })
    }

    fn special(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        if let Some((_, said)) = SYMBOLS.iter().find(|(symbol, _)| *symbol == word) {
            return self.lookup(said, None, context);
        }
        let bare = word.trim_matches('.');
        if bare.contains('.')
            && bare
                .split('.')
                .all(|part| part.chars().all(char::is_alphabetic))
            && bare.split('.').map(str::len).max().unwrap_or(0) < 3
        {
            return self.spell(word);
        }
        match word {
            "a" => Some("ɐ".to_owned()),
            "am" | "Am" | "AM" => {
                let stressed = stress.is_some_and(|stress| stress > 0.0);
                if context.next_vowel.is_none() || word != "am" || stressed {
                    self.gold.get("am").and_then(plain).map(str::to_owned)
                } else {
                    Some("ɐm".to_owned())
                }
            }
            "an" | "An" | "AN" => Some("ɐn".to_owned()),
            "I" => Some(format!("{SECONDARY}I")),
            "to" | "To" => match context.next_vowel {
                None => self.gold.get("to").and_then(plain).map(str::to_owned),
                Some(false) => Some("tə".to_owned()),
                Some(true) => Some("tʊ".to_owned()),
            },
            "the" | "The" | "THE" => Some(if context.next_vowel == Some(true) {
                "ði".to_owned()
            } else {
                "ðə".to_owned()
            }),
            "vs" | "vs." | "Vs." => self.lookup("versus", None, context),
            _ => None,
        }
    }

    fn known(&self, word: &str) -> bool {
        if self.gold.contains_key(word)
            || self.silver.contains_key(word)
            || SYMBOLS.iter().any(|(symbol, _)| *symbol == word)
        {
            return true;
        }
        if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic()) {
            return false;
        }
        if word.chars().count() == 1 {
            return true;
        }
        if word == word.to_uppercase() && self.gold.contains_key(&word.to_lowercase()) {
            return true;
        }
        let rest: String = word.chars().skip(1).collect();
        rest == rest.to_uppercase()
    }

    fn lookup(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        let mut word = word.to_owned();
        let capitals = word.chars().count() > 1 && word == word.to_uppercase();
        if word == word.to_uppercase() && !self.gold.contains_key(&word) {
            word = word.to_lowercase();
        }
        let entry = self.gold.get(&word).or_else(|| self.silver.get(&word));
        let phonemes = match entry {
            Some(Entry::Plain(phonemes)) => Some(phonemes.clone()),
            Some(Entry::Tagged {
                noun: Some(noun), ..
            }) if capitals => noun.clone(),
            Some(Entry::Tagged {
                default, at_pause, ..
            }) => match (context.next_vowel, at_pause) {
                (None, Some(at_pause)) => at_pause.clone(),
                _ => default.clone(),
            },
            None => None,
        };
        match phonemes {
            Some(phonemes) => Some(stress::apply(&phonemes, stress)),
            None => self.spell(&word),
        }
    }

    fn get_word(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        if let Some(found) = self.special(word, stress, context) {
            return Some(found);
        }
        if self.known(word) {
            return self.lookup(word, stress, context);
        }
        if let Some(stem) = word.strip_suffix("s'") {
            let possessive = format!("{stem}'s");
            if self.known(&possessive) {
                return self.lookup(&possessive, stress, context);
            }
        }
        if let Some(stem) = word.strip_suffix('\'') {
            if self.known(stem) {
                return self.lookup(stem, stress, context);
            }
        }
        self.stem_s(word, stress, context)
            .or_else(|| self.stem_ed(word, stress, context))
            .or_else(|| self.stem_ing(word, Some(stress.unwrap_or(0.5)), context))
    }

    fn stem_s(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        let length = word.chars().count();
        let stem = if length > 2
            && word.ends_with('s')
            && !word.ends_with("ss")
            && self.known(&word[..word.len() - 1])
        {
            word[..word.len() - 1].to_owned()
        } else if (word.ends_with("'s") || (length > 4 && word.ends_with("es")))
            && self.known(&word[..word.len() - 2])
        {
            word[..word.len() - 2].to_owned()
        } else if length > 4
            && word.ends_with("ies")
            && self.known(&format!("{}y", &word[..word.len() - 3]))
        {
            format!("{}y", &word[..word.len() - 3])
        } else {
            return None;
        };
        self.lookup(&stem, stress, context)
            .map(|stem| plural(&stem, self.accent))
    }

    fn stem_ed(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        let stem = if word.ends_with('d')
            && !word.ends_with("dd")
            && self.known(&word[..word.len() - 1])
        {
            &word[..word.len() - 1]
        } else if word.ends_with("ed")
            && !word.ends_with("eed")
            && self.known(&word[..word.len() - 2])
        {
            &word[..word.len() - 2]
        } else {
            return None;
        };
        self.lookup(stem, stress, context)
            .map(|stem| past(&stem, self.accent))
    }

    fn stem_ing(&self, word: &str, stress: Option<f32>, context: Context) -> Found {
        let base = word.strip_suffix("ing")?;
        let stem = if self.known(base) {
            base.to_owned()
        } else if self.known(&format!("{base}e")) {
            format!("{base}e")
        } else if doubled_before_ing(word) && self.known(&word[..word.len() - 4]) {
            word[..word.len() - 4].to_owned()
        } else {
            return None;
        };
        self.lookup(&stem, stress, context)
            .map(|stem| continuous(&stem, self.accent))
    }

    /// Phonemes for a number word such as "42", "3rd", "1,000", "3.5", "1990s" or "10:30".
    pub fn number(&self, word: &str, currency: Option<char>) -> Found {
        let suffix = NUMBER_SUFFIXES
            .iter()
            .find(|suffix| word.len() > suffix.len() && word.ends_with(*suffix))
            .copied();
        let body = suffix.map_or(word, |suffix| &word[..word.len() - suffix.len()]);
        let (negative, body) = match body.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, body),
        };
        let mut words: Vec<String> = Vec::new();
        if negative {
            words.push("minus".to_owned());
        }
        let ordinal = suffix.is_some_and(|suffix| ORDINAL_SUFFIXES.contains(&suffix));
        let plain_digits = body.replace(',', "");
        if let Some((hours, minutes)) = body.split_once(':') {
            words.extend(numbers::clock(hours.parse().ok()?, minutes.parse().ok()?)?);
        } else if let Some((unit, small)) = currency.and_then(numbers::currency) {
            words.extend(self.money(&plain_digits, unit, small)?);
        } else if let Some((whole, fraction)) = plain_digits.split_once('.') {
            words.extend(numbers::decimal(whole, fraction)?);
        } else {
            let value: u64 = plain_digits.parse().ok()?;
            let read = if ordinal {
                numbers::ordinal(value)
            } else if !negative && !body.contains(',') && plain_digits.len() == 4 {
                numbers::year(value)
            } else {
                numbers::cardinal(value)
            };
            words.extend(read);
        }
        let spoken: Vec<String> = words
            .iter()
            .map(|word| {
                let stress = (word == "point").then_some(-2.0);
                self.get_word(word, stress, Context::default())
            })
            .collect::<Option<_>>()?;
        let joined = spoken.join(" ");
        Some(match suffix {
            Some("s" | "'s") => plural(&joined, self.accent),
            Some("ed" | "'d") => past(&joined, self.accent),
            Some("ing") => continuous(&joined, self.accent),
            _ => joined,
        })
    }

    fn money(&self, amount: &str, unit: &str, small: &str) -> Option<Vec<String>> {
        let (whole, cents) = amount.split_once('.').unwrap_or((amount, ""));
        let whole: u64 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        let cents: u64 = match cents.len() {
            0 => 0,
            1 => cents.parse::<u64>().ok()? * 10,
            2 => cents.parse().ok()?,
            _ => return None,
        };
        let mut words = Vec::new();
        let add = |count: u64, name: &str, words: &mut Vec<String>| {
            words.extend(numbers::cardinal(count));
            let plural = count != 1 && name != "pence";
            words.push(if plural {
                format!("{name}s")
            } else {
                name.to_owned()
            });
        };
        if whole > 0 || cents == 0 {
            add(whole, unit, &mut words);
        }
        if cents > 0 {
            if whole > 0 {
                words.push("and".to_owned());
            }
            add(cents, small, &mut words);
        }
        Some(words)
    }
}

/// True when a word is a number with at most one of the number endings.
pub fn is_number(word: &str) -> bool {
    if !word.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let body = NUMBER_SUFFIXES
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix))
        .unwrap_or(word);
    body.chars()
        .enumerate()
        .all(|(index, c)| c.is_ascii_digit() || ",.:".contains(c) || (index == 0 && c == '-'))
}

fn doubled_before_ing(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    let Some(stem_end) = chars.len().checked_sub(4) else {
        return false;
    };
    if word.ends_with("cking") {
        return true;
    }
    stem_end >= 1
        && chars[stem_end] == chars[stem_end - 1]
        && "bcdgklmnprstvxz".contains(chars[stem_end])
}

fn last_char(phonemes: &str) -> Option<char> {
    phonemes.chars().last()
}

/// Adds the plural or possessive "-s" sound.
fn plural(stem: &str, accent: Accent) -> String {
    match last_char(stem) {
        Some(c) if VOICELESS_S.contains(c) => format!("{stem}s"),
        Some(c) if SIBILANTS.contains(c) => format!("{stem}{}z", accent.ending_vowel()),
        _ => format!("{stem}z"),
    }
}

/// Adds the past "-ed" sound, with the American flapped "t" after a vowel.
fn past(stem: &str, accent: Accent) -> String {
    let vowel = accent.ending_vowel();
    let chars: Vec<char> = stem.chars().collect();
    match chars.last() {
        Some(c) if VOICELESS_ED.contains(*c) => format!("{stem}t"),
        Some('d') => format!("{stem}{vowel}d"),
        Some('t')
            if accent == Accent::American
                && chars.len() >= 2
                && FLAP_BEFORE.contains(chars[chars.len() - 2]) =>
        {
            let head: String = chars[..chars.len() - 1].iter().collect();
            format!("{head}ɾ{vowel}d")
        }
        Some('t') => format!("{stem}{vowel}d"),
        _ => format!("{stem}d"),
    }
}

/// Adds "-ing", with the American flapped "t" after a vowel and the British "r" that comes back before one.
fn continuous(stem: &str, accent: Accent) -> String {
    let chars: Vec<char> = stem.chars().collect();
    if accent == Accent::British {
        let hidden_r =
            matches!(chars.last(), Some('ə')) || stem.ends_with("ɔː") || stem.ends_with("ɜː");
        return format!("{stem}{}ɪŋ", if hidden_r { "ɹ" } else { "" });
    }
    if chars.len() > 1
        && chars[chars.len() - 1] == 't'
        && FLAP_BEFORE.contains(chars[chars.len() - 2])
    {
        let head: String = chars[..chars.len() - 1].iter().collect();
        return format!("{head}ɾɪŋ");
    }
    format!("{stem}ɪŋ")
}

fn plain(entry: &Entry) -> Option<&str> {
    match entry {
        Entry::Plain(phonemes) => Some(phonemes),
        Entry::Tagged { default, .. } => default.as_deref(),
    }
}

fn read(text: &str) -> Result<HashMap<String, Entry>, VoiceError> {
    let raw: HashMap<String, Value> =
        serde_json::from_str(text).map_err(|error| VoiceError::Config(error.to_string()))?;
    raw.into_iter()
        .map(|(word, value)| entry(&value).map(|entry| (word, entry)))
        .collect()
}

fn entry(value: &Value) -> Result<Entry, VoiceError> {
    match value {
        Value::String(phonemes) => Ok(Entry::Plain(phonemes.clone())),
        Value::Object(uses) => Ok(Entry::Tagged {
            default: uses
                .get("DEFAULT")
                .and_then(Value::as_str)
                .map(str::to_owned),
            at_pause: uses
                .get("None")
                .map(|value| value.as_str().map(str::to_owned)),
            noun: uses
                .get("NOUN")
                .map(|value| value.as_str().map(str::to_owned)),
        }),
        other => Err(VoiceError::Config(format!(
            "a dictionary entry is neither text nor a table: {other}"
        ))),
    }
}

/** Adds the Capitalized form of every lowercase word and the lowercase form of
every Capitalized one, without replacing entries the dictionary has itself. */
fn grow(mut dictionary: HashMap<String, Entry>) -> HashMap<String, Entry> {
    let mut extra = Vec::new();
    for (word, entry) in &dictionary {
        if word.chars().count() < 2 {
            continue;
        }
        let lower = word.to_lowercase();
        let capital = capitalize(word);
        if *word == lower && *word != capital {
            extra.push((capital, entry.clone()));
        } else if *word == capitalize(&lower) {
            extra.push((lower, entry.clone()));
        }
    }
    for (word, entry) in extra {
        dictionary.entry(word).or_insert(entry);
    }
    dictionary
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon() -> Lexicon {
        Lexicon::from_json(
            Accent::American,
            r#"{"cat": "kˈæt", "date": "dˈAt", "sort": "sˈɔɹt", "open": "ˈOpən",
                "to": "tu", "am": "æm", "be": {"DEFAULT": "bi", "None": "bˈi"},
                "os": "ˈɑs", "OS": {"DEFAULT": "ˈɑs", "NOUN": null}, "O": "ˈO", "S": "ˈɛs",
                "A": "ˈA", "P": "pˈi", "I": "ˈI", "dollar": "dˈɑləɹ", "cent": "sˈɛnt",
                "five": "fˈIv", "fifty": "fˈɪfti", "and": "ænd", "ten": "tˈɛn",
                "thirty": "θˈɜɹdi", "third": "θˈɜɹd", "point": "pˈYnt", "one": "wˈʌn",
                "nineteen": "nˌIntˈin", "ninety": "nˈIndi", "nine": "nˈIn"}"#,
            r#"{"wish": "wˈɪʃ"}"#,
        )
        .expect("valid test dictionary")
    }

    fn said(word: &str) -> Option<String> {
        lexicon().word(word, Context::default())
    }

    #[test]
    fn plain_words_and_their_forms() {
        assert_eq!(said("cat").as_deref(), Some("kˈæt"));
        assert_eq!(said("cats").as_deref(), Some("kˈæts"));
        assert_eq!(said("wishes").as_deref(), Some("wˈɪʃᵻz"));
        assert_eq!(said("dated").as_deref(), Some("dˈAɾᵻd"));
        assert_eq!(said("sorting").as_deref(), Some("sˈɔɹɾɪŋ"));
        assert_eq!(said("opened").as_deref(), Some("ˈOpənd"));
        assert_eq!(said("Cat").as_deref(), Some("kˈæt"));
    }

    #[test]
    fn british_endings_have_no_flap_and_bring_the_r_back() {
        let lexicon = Lexicon::from_json(
            Accent::British,
            r#"{"date": "dˈAt", "stir": "stˈɜː", "see": "sˈiː", "page": "pˈAʤ"}"#,
            "{}",
        )
        .expect("valid test dictionary");
        let said = |word: &str| lexicon.word(word, Context::default());
        assert_eq!(said("dated").as_deref(), Some("dˈAtɪd"));
        assert_eq!(said("pages").as_deref(), Some("pˈAʤɪz"));
        assert_eq!(said("stirring").as_deref(), Some("stˈɜːɹɪŋ"));
        assert_eq!(said("seeing").as_deref(), Some("sˈiːɪŋ"));
    }

    #[test]
    fn small_words_follow_the_next_sound() {
        let lexicon = lexicon();
        let vowel = Context {
            next_vowel: Some(true),
        };
        let consonant = Context {
            next_vowel: Some(false),
        };
        assert_eq!(lexicon.word("the", vowel).as_deref(), Some("ði"));
        assert_eq!(lexicon.word("the", consonant).as_deref(), Some("ðə"));
        assert_eq!(lexicon.word("to", consonant).as_deref(), Some("tə"));
        assert_eq!(
            lexicon.word("be", Context::default()).as_deref(),
            Some("bˈi")
        );
        assert_eq!(lexicon.word("be", consonant).as_deref(), Some("bi"));
    }

    #[test]
    fn acronyms_are_spelled() {
        assert_eq!(said("AP").as_deref(), Some("ˌApˈi"));
        assert_eq!(said("OS").as_deref(), Some("ˌOˈɛs"));
        assert_eq!(said("os").as_deref(), Some("ˈɑs"));
    }

    #[test]
    fn numbers_money_and_times() {
        let lexicon = lexicon();
        assert_eq!(said("1999").as_deref(), Some("nˌIntˈin nˈIndi nˈIn"));
        assert_eq!(said("3rd").as_deref(), Some("θˈɜɹd"));
        assert_eq!(said("10:30").as_deref(), Some("tˈɛn θˈɜɹdi"));
        assert_eq!(
            lexicon.number("5.50", Some('$')).as_deref(),
            Some("fˈIv dˈɑləɹz ænd fˈɪfti sˈɛnts")
        );
        assert_eq!(
            lexicon.number("1", Some('$')).as_deref(),
            Some("wˈʌn dˈɑləɹ")
        );
        assert!(is_number("1,000"));
        assert!(!is_number("abc"));
    }

    #[test]
    fn unknown_words_are_none() {
        assert_eq!(said("zzzq"), None);
    }
}
