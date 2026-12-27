/*!
    The two kinds of English the voice model speaks. Each has dictionaries of
    its own; what differs in the rules for endings and guessed words is here.
*/

use serde::Deserialize;

use super::stress;

/// Which English a voice speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    American,
    British,
}

/// American sounds and what a British speaker says for them.
const BRITISH_SOUNDS: [(char, char); 5] =
    [('æ', 'a'), ('ɑ', 'ɒ'), ('O', 'Q'), ('ᵻ', 'ɪ'), ('ɾ', 't')];
/// Marks a vowel as long.
const LONG: char = 'ː';
/// Vowels that are long where the stress falls on them.
const LONG_STRESSED: &str = "iu";
/// Vowels an "r" after them makes long.
const LONG_BEFORE_R: &str = "ɑɔɜ";

impl Accent {
    /// The unstressed vowel in "-es" and "-ed".
    pub fn ending_vowel(self) -> &'static str {
        match self {
            Self::American => "ᵻ",
            Self::British => "ɪ",
        }
    }

    /// Phonemes worked out by American rules, as this accent says them.
    pub fn say(self, american: String) -> String {
        match self {
            Self::American => american,
            Self::British => british(&american),
        }
    }
}

/// An "r" is heard only before a vowel, and what it leaves behind is long.
fn british(american: &str) -> String {
    let sounds: Vec<char> = american.chars().collect();
    let mut said = String::with_capacity(american.len() + 4);
    for (at, &sound) in sounds.iter().enumerate() {
        let next = sounds.get(at + 1).copied();
        let after = sounds[at + 1..]
            .iter()
            .copied()
            .find(|&c| c != stress::PRIMARY && c != stress::SECONDARY);
        if sound == 'ɹ' {
            if after.is_some_and(stress::is_vowel) {
                said.push(sound);
            }
            continue;
        }
        if next == Some('ɹ') && LONG_BEFORE_R.contains(sound) {
            said.push(sound);
            said.push(LONG);
            continue;
        }
        // A word from the British dictionary has its long vowels marked already.
        if next == Some(LONG) {
            said.push(sound);
            continue;
        }
        let swapped = BRITISH_SOUNDS.iter().find(|(from, _)| *from == sound);
        said.push(swapped.map_or(sound, |&(_, to)| to));
        let stressed = at > 0 && matches!(sounds[at - 1], stress::PRIMARY | stress::SECONDARY);
        if stressed && LONG_STRESSED.contains(sound) {
            said.push(LONG);
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guessed_words_lose_their_r_and_gain_british_vowels() {
        let say = |american: &str| Accent::British.say(american.to_owned());
        assert_eq!(say("kˈɑɹ"), "kˈɑː");
        assert_eq!(say("tˈiʧəɹ"), "tˈiːʧə");
        assert_eq!(say("ɡˈOt"), "ɡˈQt");
        assert_eq!(say("kɹˈæb"), "kɹˈab");
        assert_eq!(say("bˈɛɾəɹ"), "bˈɛtə");
        assert_eq!(say("kwˈɪkli"), "kwˈɪkli");
        assert_eq!(say("sˈiː"), "sˈiː", "a British word stays as it is");
        assert_eq!(Accent::American.say("kˈɑɹ".into()), "kˈɑɹ");
    }
}
