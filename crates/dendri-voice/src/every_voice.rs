/*!
    Whether every voice Dendri offers can be understood: each says a few lines,
    and Dendri's own recognizer writes down what it hears. Run it with
    `cargo test --release -p dendri-voice every_voice -- --ignored --nocapture`.
    With `DENDRI_SPEECH_DIR` set, what each voice said is saved there to listen to.
*/

use std::path::PathBuf;

use crate::hearing::Recognizer;
use crate::{Engine, VoiceConfig};

/// What each voice says: everyday replies, with names, a number and a time.
const LINES: [&str; 6] = [
    "Hello. This is how I'll sound when I answer you.",
    "I sorted your downloads folder by date, and moved the old pictures.",
    "The weather today is warm, with a little rain in the afternoon.",
    "Your meeting with Maria starts at three thirty, in the small room.",
    "I found four files about the budget. Should I open the newest one?",
    "Something went wrong while saving the letter, so I tried again.",
];
/// Samples a second the recognizer takes.
const HEARD_RATE: u32 = 16_000;
/// The most words, of a hundred, that may be heard wrong.
const MOST_WRONG: usize = 12;

#[test]
#[ignore = "speaks and hears a few minutes of sound; needs the voice files"]
fn every_voice_is_understood() {
    let config = VoiceConfig::built_in().expect("voice.toml is valid");
    let mut engine = Engine::load().expect("the voice files are installed");
    let mut recognizer = Recognizer::load().expect("the recognizer loads");
    let mut hard = Vec::new();
    for voice in &config.voices {
        let (mut words, mut wrong) = (0, 0);
        let (mut whole, mut misheard) = (Vec::new(), Vec::new());
        for line in LINES {
            let speech = engine.speak(line, &voice.id, 1.0).expect("it speaks");
            whole.extend_from_slice(&speech.samples);
            let sound = slowed(&speech.samples, speech.sample_rate, HEARD_RATE);
            let heard = recognizer
                .understand_in(&sound, Some("en"))
                .expect("it is heard");
            let (said, heard) = (plain(line), plain(&heard.text));
            let errors = differences(&said, &heard);
            words += said.len();
            wrong += errors;
            if errors > 0 {
                misheard.push(heard.join(" "));
            }
        }
        let share = wrong * 100 / words;
        if let Some(folder) = std::env::var_os("DENDRI_SPEECH_DIR").map(PathBuf::from) {
            let sound = crate::wav(&whole, engine.config().model.sample_rate);
            std::fs::write(folder.join(format!("{}.wav", voice.name)), sound).expect("written");
        }
        println!("{:<10} {share:>3} of 100 wrong {misheard:?}", voice.name);
        if share > MOST_WRONG {
            hard.push(voice.name.clone());
        }
    }
    assert!(hard.is_empty(), "hard to understand: {hard:?}");
}

/// `samples` at a lower rate, each new one between the two it falls between.
fn slowed(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    let step = f64::from(from) / f64::from(to);
    let count = (samples.len() as f64 / step) as usize;
    (0..count)
        .map(|index| {
            let at = index as f64 * step;
            let (left, part) = (at as usize, at.fract() as f32);
            let right = samples.get(left + 1).copied().unwrap_or_default();
            samples[left] * (1.0 - part) + right * part
        })
        .collect()
}

/// The words of `text` in lower case, with numbers written the way the lines have them.
fn plain(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace("3.30", "three thirty")
        .replace("3:30", "three thirty")
        .replace("330", "three thirty")
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .map(|word| match word {
            "4" => "four".to_owned(),
            other => other.to_owned(),
        })
        .collect()
}

/// How many words were left out, added or swapped.
fn differences(said: &[String], heard: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (at, word) in said.iter().enumerate() {
        let mut corner = row[0];
        row[0] = at + 1;
        for (index, other) in heard.iter().enumerate() {
            let swapped = corner + usize::from(word != other);
            corner = row[index + 1];
            row[index + 1] = swapped.min(corner + 1).min(row[index] + 1);
        }
    }
    row[heard.len()]
}
