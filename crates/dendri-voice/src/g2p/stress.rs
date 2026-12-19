//! Stress marks on phoneme strings, in the notation the voice model was trained on.

pub const PRIMARY: char = 'ˈ';
pub const SECONDARY: char = 'ˌ';
const VOWELS: &str = "AIOQWYaiuæɑɒɔəɛɜɪʊʌᵻ";
const CONSONANTS: &str = "bdfhjklmnpstvwzðŋɡɹɾʃʒʤʧθ";
const DIPHTHONGS: &str = "AIOQWYʤʧ";

pub fn is_vowel(c: char) -> bool {
    VOWELS.contains(c)
}

pub fn is_consonant(c: char) -> bool {
    CONSONANTS.contains(c)
}

fn has_stress(phonemes: &str) -> bool {
    phonemes.contains(PRIMARY) || phonemes.contains(SECONDARY)
}

fn has_vowel(phonemes: &str) -> bool {
    phonemes.chars().any(is_vowel)
}

/// How heavy a word sounds, used to pick which parts of a compound keep their stress.
pub fn weight(phonemes: &str) -> usize {
    phonemes
        .chars()
        .map(|c| if DIPHTHONGS.contains(c) { 2 } else { 1 })
        .sum()
}

/// Moves each stress mark to just before the next vowel, where the model expects it.
fn restress(phonemes: &str) -> String {
    let chars: Vec<char> = phonemes.chars().collect();
    let mut keyed: Vec<(f32, char)> = chars
        .iter()
        .enumerate()
        .map(|(index, &c)| {
            let key = if c == PRIMARY || c == SECONDARY {
                chars[index..]
                    .iter()
                    .position(|&next| is_vowel(next))
                    .map_or(index as f32, |offset| (index + offset) as f32 - 0.5)
            } else {
                index as f32
            };
            (key, c)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, c)| c).collect()
}

/** Applies a stress level to a word's phonemes. Levels below -1 remove stress, -1
and the half levels soften it, 1 and above make sure the word carries one. */
pub fn apply(phonemes: &str, stress: Option<f32>) -> String {
    let Some(stress) = stress else {
        return phonemes.to_owned();
    };
    let softens = stress == 0.0 || stress == -0.5;
    if stress < -1.0 {
        phonemes.replace([PRIMARY, SECONDARY], "")
    } else if stress == -1.0 || (softens && phonemes.contains(PRIMARY)) {
        phonemes
            .replace(SECONDARY, "")
            .replace(PRIMARY, &SECONDARY.to_string())
    } else if [0.0, 0.5, 1.0].contains(&stress) && !has_stress(phonemes) {
        if has_vowel(phonemes) {
            restress(&format!("{SECONDARY}{phonemes}"))
        } else {
            phonemes.to_owned()
        }
    } else if stress >= 1.0 && !phonemes.contains(PRIMARY) && phonemes.contains(SECONDARY) {
        phonemes.replace(SECONDARY, &PRIMARY.to_string())
    } else if stress > 1.0 && !has_stress(phonemes) {
        if has_vowel(phonemes) {
            restress(&format!("{PRIMARY}{phonemes}"))
        } else {
            phonemes.to_owned()
        }
    } else {
        phonemes.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_moves_before_the_first_vowel() {
        assert_eq!(apply("kæt", Some(2.0)), "kˈæt");
        assert_eq!(apply("kæt", Some(0.5)), "kˌæt");
    }

    #[test]
    fn softening_and_removing_stress() {
        assert_eq!(apply("ˈɪnvˌYs", Some(-1.0)), "ˌɪnvYs");
        assert_eq!(apply("ˈɪnvˌYs", Some(-2.0)), "ɪnvYs");
        assert_eq!(apply("ˌæt", Some(2.0)), "ˈæt");
        assert_eq!(apply("ˈæt", None), "ˈæt");
    }

    #[test]
    fn words_without_vowels_are_left_alone() {
        assert_eq!(apply("st", Some(2.0)), "st");
    }
}
