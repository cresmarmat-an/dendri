/*!
    A best guess for words the dictionaries lack, such as names, brands and new
    words. It first looks for a known word inside, with a common ending or
    beginning ("newest", "unzip") or as two joined words ("taskbar"), and only
    then sounds the word out from its spelling.
*/

use super::lexicon::{Context, Lexicon};
use super::stress::{self, PRIMARY};

/// Common endings, with the sound each adds to a known stem.
const ENDINGS: [(&str, &str); 14] = [
    ("est", "ᵻst"),
    ("ers", "əɹz"),
    ("er", "əɹ"),
    ("ly", "li"),
    ("ness", "nəs"),
    ("ful", "fəl"),
    ("less", "ləs"),
    ("ments", "mənts"),
    ("ment", "mənt"),
    ("able", "əbᵊl"),
    ("ish", "ɪʃ"),
    ("ize", "ˌIz"),
    ("ized", "ˌIzd"),
    ("y", "i"),
];
/// Common beginnings, with their sound.
const BEGINNINGS: [(&str, &str); 9] = [
    ("un", "ˌʌn"),
    ("re", "ɹˌi"),
    ("pre", "pɹˌi"),
    ("dis", "dˌɪs"),
    ("mis", "mˌɪs"),
    ("non", "nˌɑn"),
    ("over", "ˌOvəɹ"),
    ("under", "ˌʌndəɹ"),
    ("out", "ˌWt"),
];
/// The shortest part of a joined word that counts as a word of its own.
const SHORTEST_PART: usize = 3;

/** Letter groups and their sounds, longest first. A group marked with a leading
`^` only counts at the start of a word. */
const SPELLINGS: [(&str, &str); 43] = [
    ("tion", "ʃən"),
    ("sion", "ʒən"),
    ("ture", "ʧəɹ"),
    ("ough", "O"),
    ("eigh", "A"),
    ("igh", "I"),
    ("tch", "ʧ"),
    ("dge", "ʤ"),
    ("sch", "sk"),
    ("^kn", "n"),
    ("^wr", "ɹ"),
    ("ph", "f"),
    ("sh", "ʃ"),
    ("ch", "ʧ"),
    ("th", "θ"),
    ("ck", "k"),
    ("ng", "ŋ"),
    ("qu", "kw"),
    ("wh", "w"),
    ("ee", "i"),
    ("ea", "i"),
    ("oo", "u"),
    ("ai", "A"),
    ("ay", "A"),
    ("oa", "O"),
    ("ow", "W"),
    ("ou", "W"),
    ("oi", "Y"),
    ("oy", "Y"),
    ("au", "ɔ"),
    ("aw", "ɔ"),
    ("ew", "u"),
    ("ie", "i"),
    ("ei", "A"),
    ("er", "əɹ"),
    ("ar", "ɑɹ"),
    ("or", "ɔɹ"),
    ("ir", "ɜɹ"),
    ("ur", "ɜɹ"),
    ("x", "ks"),
    ("j", "ʤ"),
    ("r", "ɹ"),
    ("g", "ɡ"),
];
/// Short vowels, and the long sound a vowel takes before a consonant and a silent "e".
const VOWEL_SOUNDS: [(char, &str, &str); 5] = [
    ('a', "æ", "A"),
    ('e', "ɛ", "i"),
    ('i', "ɪ", "I"),
    ('o', "ɑ", "O"),
    ('u', "ʌ", "u"),
];

/// The phonemes Dendri guesses for an unknown word, or None for a word with no letters.
pub fn guess(lexicon: &Lexicon, word: &str) -> Option<String> {
    by_american_rules(lexicon, word).map(|phonemes| lexicon.accent().say(phonemes))
}

fn by_american_rules(lexicon: &Lexicon, word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    if !lower.chars().all(|c| c.is_ascii_alphabetic()) || lower.is_empty() {
        return None;
    }
    if word.chars().count() <= 4 && word.chars().all(|c| c.is_ascii_uppercase()) {
        return lexicon.spell(word);
    }
    with_ending(lexicon, &lower)
        .or_else(|| with_beginning(lexicon, &lower))
        .or_else(|| joined(lexicon, &lower))
        .or_else(|| sounded_out(&lower))
}

fn known(lexicon: &Lexicon, word: &str) -> Option<String> {
    lexicon.word(word, Context::default())
}

fn with_ending(lexicon: &Lexicon, word: &str) -> Option<String> {
    for (ending, sound) in ENDINGS {
        let Some(stem) = word.strip_suffix(ending) else {
            continue;
        };
        if stem.len() < SHORTEST_PART {
            continue;
        }
        for candidate in stems(stem) {
            if let Some(phonemes) = known(lexicon, &candidate) {
                return Some(format!("{phonemes}{sound}"));
            }
        }
    }
    None
}

/// The stem as written, with a dropped "e", with "i" back to "y", and undoubled.
fn stems(stem: &str) -> Vec<String> {
    let mut found = vec![stem.to_owned(), format!("{stem}e")];
    if let Some(head) = stem.strip_suffix('i') {
        found.push(format!("{head}y"));
    }
    let chars: Vec<char> = stem.chars().collect();
    if chars.len() >= 2 && chars[chars.len() - 1] == chars[chars.len() - 2] {
        found.push(chars[..chars.len() - 1].iter().collect());
    }
    found
}

fn with_beginning(lexicon: &Lexicon, word: &str) -> Option<String> {
    BEGINNINGS.iter().find_map(|(beginning, sound)| {
        let rest = word.strip_prefix(beginning)?;
        if rest.len() < SHORTEST_PART {
            return None;
        }
        known(lexicon, rest).map(|phonemes| format!("{sound}{phonemes}"))
    })
}

/// Two known words written as one, the second said with less stress.
fn joined(lexicon: &Lexicon, word: &str) -> Option<String> {
    (SHORTEST_PART..=word.len().saturating_sub(SHORTEST_PART))
        .rev()
        .find_map(|split| {
            let first = known(lexicon, &word[..split])?;
            let second = known(lexicon, &word[split..])?;
            Some(format!("{first}{}", stress::apply(&second, Some(-1.0))))
        })
}

/** Sounds a word out from its spelling: letter groups first, a silent final "e"
that lengthens the vowel before it, then single letters, with the stress on
the first vowel. */
fn sounded_out(word: &str) -> Option<String> {
    let chars: Vec<char> = word.chars().collect();
    let silent_e = chars.len() > 2
        && chars[chars.len() - 1] == 'e'
        && !is_vowel_letter(chars[chars.len() - 2])
        && is_vowel_letter(chars[chars.len() - 3]);
    let spoken_len = if silent_e {
        chars.len() - 1
    } else {
        chars.len()
    };
    let mut sounds = String::new();
    let mut index = 0;
    while index < spoken_len {
        let rest: String = chars[index..spoken_len].iter().collect();
        if let Some((group, sound)) = SPELLINGS.iter().find(|(group, _)| {
            let fits = match group.strip_prefix('^') {
                Some(start) => index == 0 && rest.starts_with(start),
                None => rest.starts_with(group),
            };
            // A vowel and "r" before another vowel are said apart, as in "kokoro".
            let r_before_vowel = group.len() == 2
                && group.ends_with('r')
                && rest.chars().nth(2).is_some_and(is_vowel_letter);
            fits && !r_before_vowel
        }) {
            sounds.push_str(sound);
            index += group.trim_start_matches('^').len();
            continue;
        }
        let letter = chars[index];
        let next = chars.get(index + 1).copied();
        let lengthened = silent_e && index + 2 == spoken_len;
        sounds.push_str(&letter_sound(letter, next, index, spoken_len, lengthened));
        // A doubled consonant is said once.
        index += if next == Some(letter) && !is_vowel_letter(letter) {
            2
        } else {
            1
        };
    }
    let first_vowel = sounds.chars().position(stress::is_vowel)?;
    let mut stressed: String = sounds.chars().take(first_vowel).collect();
    stressed.push(PRIMARY);
    stressed.extend(sounds.chars().skip(first_vowel));
    Some(stressed)
}

fn letter_sound(
    letter: char,
    next: Option<char>,
    index: usize,
    length: usize,
    lengthened: bool,
) -> String {
    if let Some((_, short, long)) = VOWEL_SOUNDS.iter().find(|(vowel, _, _)| *vowel == letter) {
        // A vowel at the very end of a word is said long, as in "Dendri" or "logo".
        let last = index + 1 == length;
        let sound = if lengthened || (last && letter != 'e') {
            long
        } else {
            short
        };
        return match (letter, last) {
            ('i', true) => "i".to_owned(),
            _ => (*sound).to_owned(),
        };
    }
    match letter {
        'c' if matches!(next, Some('e' | 'i' | 'y')) => "s".to_owned(),
        'c' => "k".to_owned(),
        's' if index > 0 && index + 1 < length && next.is_some_and(is_vowel_letter) => {
            "z".to_owned()
        }
        'y' if index == 0 => "j".to_owned(),
        'y' if index + 1 == length => "i".to_owned(),
        'y' => "ɪ".to_owned(),
        other => other.to_string(),
    }
}

fn is_vowel_letter(letter: char) -> bool {
    "aeiou".contains(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon() -> Lexicon {
        Lexicon::from_json(
            crate::g2p::Accent::American,
            r#"{"new": "nˈu", "zip": "zˈɪp", "task": "tˈæsk", "bar": "bˈɑɹ", "A": "ˈA", "P": "pˈi", "I": "ˈI"}"#,
            "{}",
        )
        .expect("valid test dictionary")
    }

    #[test]
    fn known_parts_come_first() {
        let lexicon = lexicon();
        assert_eq!(guess(&lexicon, "newest").as_deref(), Some("nˈuᵻst"));
        assert_eq!(guess(&lexicon, "unzip").as_deref(), Some("ˌʌnzˈɪp"));
        assert_eq!(guess(&lexicon, "taskbar").as_deref(), Some("tˈæskbˌɑɹ"));
        assert_eq!(guess(&lexicon, "API").as_deref(), Some("ˌApˌiˈI"));
    }

    #[test]
    fn other_words_are_sounded_out() {
        let lexicon = lexicon();
        assert_eq!(guess(&lexicon, "dendri").as_deref(), Some("dˈɛndɹi"));
        assert_eq!(guess(&lexicon, "Dendri").as_deref(), Some("dˈɛndɹi"));
        assert_eq!(guess(&lexicon, "kokoro").as_deref(), Some("kˈɑkɑɹO"));
        assert_eq!(guess(&lexicon, "zane").as_deref(), Some("zˈAn"));
        assert_eq!(guess(&lexicon, "café"), None);
    }
}
