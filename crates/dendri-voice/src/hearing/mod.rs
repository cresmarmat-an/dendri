/*!
    Dendri's own hearing: Whisper, run offline through ONNX Runtime, turns a
    stretch of speech into text. It listens for the languages `voice.toml` names,
    every language Whisper knows unless it says otherwise, and picks whichever it
    hears. Whisper base ships with Dendri; Whisper small, which hears languages
    other than English much better, is downloaded when the user asks.

    `Recognizer` takes 16 kHz mono audio; finding where speech starts and stops,
    and recording it, happen in the app.
*/

mod mel;

use std::path::{Path, PathBuf};

use base64::Engine as _;
use ort::session::Session;
use ort::value::{DynValue, Tensor};

use crate::config::{Hearing, VoiceConfig};
use crate::runtime::{self, Purpose};
use crate::{voice_dir, VoiceError};

pub use mel::SAMPLE_RATE;

/// Listed in `languages` to listen for every language the model knows.
pub const ALL_LANGUAGES: &str = "all";
/// Model input and output names.
const MEL_INPUT: &str = "mel";
const TOKENS_INPUT: &str = "tokens";
const SELF_K_INPUT: &str = "in_n_layer_self_k_cache";
const SELF_V_INPUT: &str = "in_n_layer_self_v_cache";
const CROSS_K: &str = "n_layer_cross_k";
const CROSS_V: &str = "n_layer_cross_v";
const OFFSET_INPUT: &str = "offset";
const LOGITS: &str = "logits";
const SELF_K_OUTPUT: &str = "out_n_layer_self_k_cache";
const SELF_V_OUTPUT: &str = "out_n_layer_self_v_cache";
/// A phrase that repeats this many times in a row is the model looping, not speech.
const LOOP_REPEATS: usize = 3;
/// The longest phrase, in tokens, checked for looping.
const LOOP_PHRASE: usize = 8;

/// What one stretch of speech was understood as.
#[derive(Debug, Clone, PartialEq)]
pub struct Understood {
    pub text: String,
    /// Whisper's code for the language it heard, such as "en".
    pub language: String,
}

/// Token ids and sizes the model was exported with.
struct Layout {
    start: i64,
    end: i64,
    transcribe: i64,
    no_timestamps: i64,
    no_speech: i64,
    layers: usize,
    context: usize,
    width: usize,
    /// The listened-for languages and their tokens.
    languages: Vec<(String, i64)>,
}

pub struct Recognizer {
    config: Hearing,
    encoder: Session,
    decoder: Session,
    layout: Layout,
    words: Vec<Vec<u8>>,
    mel: mel::Mel,
}

/// The folder with the recognizer's files, or None when they are not installed.
pub fn hearing_dir(config: &VoiceConfig) -> Option<PathBuf> {
    let dir = voice_dir(config)?;
    let hearing = &config.hearing;
    [&hearing.encoder, &hearing.decoder, &hearing.tokens]
        .iter()
        .all(|file| dir.join(file).is_file())
        .then_some(dir)
}

impl Recognizer {
    /// Loads Whisper base from the voice folder.
    pub fn load() -> Result<Self, VoiceError> {
        let config = VoiceConfig::built_in()?;
        let dir = hearing_dir(&config).ok_or(VoiceError::NotInstalled)?;
        let hearing = &config.hearing;
        let (encoder, decoder) = (dir.join(&hearing.encoder), dir.join(&hearing.decoder));
        Self::load_from(&config, &dir, &encoder, &decoder, "Whisper base")
    }

    /** Loads the larger recognizer from `larger_dir`, where it was downloaded,
    with the runtime and word table from the voice folder. */
    pub fn load_larger(larger_dir: &Path) -> Result<Self, VoiceError> {
        let config = VoiceConfig::built_in()?;
        let dir = hearing_dir(&config).ok_or(VoiceError::NotInstalled)?;
        let larger =
            config.hearing.larger.clone().ok_or_else(|| {
                VoiceError::Config("voice.toml names no larger recognizer".into())
            })?;
        let encoder = larger_dir.join(&larger.encoder);
        let decoder = larger_dir.join(&larger.decoder);
        if !encoder.is_file() || !decoder.is_file() {
            return Err(VoiceError::NotInstalled);
        }
        Self::load_from(&config, &dir, &encoder, &decoder, &larger.name)
    }

    fn load_from(
        config: &VoiceConfig,
        dir: &Path,
        encoder: &Path,
        decoder: &Path,
        name: &str,
    ) -> Result<Self, VoiceError> {
        let _working = runtime::working()?;
        let hearing = config.hearing.clone();
        let encoder = runtime::open(config, dir, encoder, Purpose::Hearing)?;
        let decoder = runtime::open(config, dir, decoder, Purpose::Hearing)?;
        let layout = Layout::read(&encoder, &hearing.languages)?;
        let text = std::fs::read_to_string(dir.join(&hearing.tokens)).map_err(|source| {
            VoiceError::File {
                file: hearing.tokens.clone(),
                source,
            }
        })?;
        let words = read_words(&text)?;
        tracing::info!(
            model = name,
            languages = layout.languages.len(),
            "Dendri's hearing is ready"
        );
        Ok(Self {
            config: hearing,
            encoder,
            decoder,
            layout,
            words,
            mel: mel::Mel::new(),
        })
    }

    pub fn config(&self) -> &Hearing {
        &self.config
    }

    /** Understands up to 30 seconds of 16 kHz mono audio. A stretch the model
    judges to hold no speech comes back with empty text. */
    pub fn understand(&mut self, audio: &[f32]) -> Result<Understood, VoiceError> {
        self.understand_in(audio, None)
    }

    /** Like `understand`, but writes down what it hears in `language`, a
    Whisper code such as "en", when the model knows it, instead of the
    language it finds likeliest. */
    pub fn understand_in(
        &mut self,
        audio: &[f32],
        language: Option<&str>,
    ) -> Result<Understood, VoiceError> {
        let _working = runtime::working()?;
        let features = self.mel.features(audio);
        let mel = Tensor::from_array(([1_usize, mel::BANDS, mel::FRAMES], features))?;
        let mut outputs = self.encoder.run(ort::inputs![MEL_INPUT => mel])?;
        let missing = || VoiceError::Model("the recognizer's encoder returned nothing".into());
        let cross_k = outputs.remove(CROSS_K).ok_or_else(missing)?;
        let cross_v = outputs.remove(CROSS_V).ok_or_else(missing)?;
        drop(outputs);

        // The first step finds the language and whether anything was said at all.
        let mut step = Step::new(&self.layout, cross_k, cross_v)?;
        let first = step.run(&mut self.decoder, &[self.layout.start])?;
        let language = self.pick_language(&first, language);
        if chance(&first, self.layout.no_speech) > self.config.no_speech {
            return Ok(Understood {
                text: String::new(),
                language: language.0,
            });
        }
        /* The cache already holds the start token, so the rest of the prompt
        follows it. The model takes several tokens at once only from the start,
        so they go one at a time. */
        let mut logits = first;
        for token in [
            language.1,
            self.layout.transcribe,
            self.layout.no_timestamps,
        ] {
            logits = step.run(&mut self.decoder, &[token])?;
        }
        let mut said: Vec<i64> = Vec::new();
        while said.len() < self.config.max_tokens {
            let next = best(&logits);
            if next == self.layout.end || looping(&said) {
                break;
            }
            said.push(next);
            logits = step.run(&mut self.decoder, &[next])?;
        }
        Ok(Understood {
            text: self.text(&said),
            language: language.0,
        })
    }

    /// `wanted` when it is listened for, else the listened-for language the model finds likeliest.
    fn pick_language(&self, logits: &[f32], wanted: Option<&str>) -> (String, i64) {
        if let Some(found) = wanted.and_then(|code| {
            self.layout
                .languages
                .iter()
                .find(|(known, _)| known == code)
        }) {
            return found.clone();
        }
        self.layout
            .languages
            .iter()
            .max_by(|a, b| logits[a.1 as usize].total_cmp(&logits[b.1 as usize]))
            .cloned()
            .unwrap_or_else(|| self.layout.languages[0].clone())
    }

    fn text(&self, said: &[i64]) -> String {
        let bytes: Vec<u8> = said
            .iter()
            .filter(|&&token| token < self.layout.end)
            .filter_map(|&token| self.words.get(token as usize))
            .flatten()
            .copied()
            .collect();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }
}

/** The decoder's running state: its own attention cache and the encoder's
output. Both stay as runtime values from one step to the next, since copying
them out and back in every token costs far more than the step itself. */
struct Step {
    self_k: DynValue,
    self_v: DynValue,
    cross_k: DynValue,
    cross_v: DynValue,
    offset: i64,
}

impl Step {
    fn new(layout: &Layout, cross_k: DynValue, cross_v: DynValue) -> Result<Self, VoiceError> {
        let shape = [layout.layers, 1, layout.context, layout.width];
        let size = shape.iter().product();
        let empty = || Tensor::from_array((shape, vec![0.0_f32; size])).map(Tensor::into_dyn);
        Ok(Self {
            self_k: empty()?,
            self_v: empty()?,
            cross_k,
            cross_v,
            offset: 0,
        })
    }

    /// Feeds `tokens`, keeps the cache, and returns the logits for the next token.
    fn run(&mut self, decoder: &mut Session, tokens: &[i64]) -> Result<Vec<f32>, VoiceError> {
        let mut outputs = decoder.run(ort::inputs![
            TOKENS_INPUT => Tensor::from_array(([1_usize, tokens.len()], tokens.to_vec()))?,
            SELF_K_INPUT => &self.self_k,
            SELF_V_INPUT => &self.self_v,
            CROSS_K => &self.cross_k,
            CROSS_V => &self.cross_v,
            OFFSET_INPUT => Tensor::from_array(([1_usize], vec![self.offset]))?,
        ])?;
        let missing = || VoiceError::Model("the recognizer's decoder returned nothing".into());
        let last = {
            let (shape, logits) = outputs[LOGITS].try_extract_tensor::<f32>()?;
            let vocabulary = shape.last().map_or(0, |&size| size.max(0) as usize);
            if vocabulary == 0 || logits.len() < vocabulary {
                return Err(VoiceError::Model(
                    "the recognizer returned no scores".into(),
                ));
            }
            logits[logits.len() - vocabulary..].to_vec()
        };
        let self_k = outputs.remove(SELF_K_OUTPUT).ok_or_else(missing)?;
        let self_v = outputs.remove(SELF_V_OUTPUT).ok_or_else(missing)?;
        drop(outputs);
        self.self_k = self_k;
        self.self_v = self_v;
        self.offset += tokens.len() as i64;
        Ok(last)
    }
}

impl Layout {
    fn read(encoder: &Session, listened: &[String]) -> Result<Self, VoiceError> {
        let metadata = encoder.metadata()?;
        let text = |key: &str| {
            metadata
                .custom(key)
                .ok_or_else(|| VoiceError::Model(format!("the recognizer has no {key}")))
        };
        let number = |key: &str| -> Result<i64, VoiceError> {
            text(key)?
                .parse()
                .map_err(|_| VoiceError::Model(format!("the recognizer's {key} is not a number")))
        };
        let size = |key: &str| number(key).map(|value| value.max(0) as usize);
        let codes = text("all_language_codes")?;
        let tokens = text("all_language_tokens")?;
        let all: Vec<(String, i64)> = codes
            .split(',')
            .zip(tokens.split(','))
            .filter_map(|(code, token)| Some((code.trim().to_owned(), token.trim().parse().ok()?)))
            .collect();
        let languages: Vec<(String, i64)> = if listened.iter().any(|code| code == ALL_LANGUAGES) {
            all
        } else {
            listened
                .iter()
                .filter_map(|code| all.iter().find(|(known, _)| known == code).cloned())
                .collect()
        };
        if languages.is_empty() {
            return Err(VoiceError::Config(format!(
                "the recognizer knows none of the languages {listened:?}"
            )));
        }
        Ok(Self {
            start: number("sot")?,
            end: number("eot")?,
            transcribe: number("transcribe")?,
            no_timestamps: number("no_timestamps")?,
            no_speech: number("no_speech")?,
            layers: size("n_text_layer")?,
            context: size("n_text_ctx")?,
            width: size("n_text_state")?,
            languages,
        })
    }
}

/// The token table: each line is a token's bytes in base64 and its id.
fn read_words(text: &str) -> Result<Vec<Vec<u8>>, VoiceError> {
    let mut words: Vec<Vec<u8>> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (encoded, id) = line
            .rsplit_once(' ')
            .ok_or_else(|| VoiceError::Config(format!("a token line is malformed: {line:?}")))?;
        let id: usize = id
            .trim()
            .parse()
            .map_err(|_| VoiceError::Config(format!("a token id is not a number: {line:?}")))?;
        // A few special tokens are stored as a bare "=", which stands for no text.
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap_or_default();
        if words.len() <= id {
            words.resize(id + 1, Vec::new());
        }
        words[id] = bytes;
    }
    Ok(words)
}

/// The token with the highest score.
fn best(logits: &[f32]) -> i64 {
    logits
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(index, _)| index as i64)
}

/// The probability of one token among all, from raw scores.
fn chance(logits: &[f32], token: i64) -> f32 {
    let Some(&score) = logits.get(token as usize) else {
        return 0.0;
    };
    let top = logits.iter().copied().fold(f32::MIN, f32::max);
    let total: f32 = logits.iter().map(|value| (value - top).exp()).sum();
    (score - top).exp() / total
}

/// True when the last few tokens repeat the same phrase `LOOP_REPEATS` times running.
fn looping(said: &[i64]) -> bool {
    (1..=LOOP_PHRASE).any(|length| {
        let needed = length * LOOP_REPEATS;
        said.len() >= needed && {
            let tail = &said[said.len() - needed..];
            tail.chunks(length).all(|chunk| chunk == &tail[..length])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_read_from_base64_lines() {
        let words = read_words("aGk= 0\nIHRoZXJl 2\n= 3\n").expect("valid table");
        assert!(words[3].is_empty());
        assert_eq!(words[0], b"hi");
        assert!(words[1].is_empty());
        assert_eq!(words[2], b" there");
        assert!(read_words("nonsense").is_err());
    }

    #[test]
    fn scores_pick_the_best_token_and_its_chance() {
        assert_eq!(best(&[0.1, 3.0, 2.0]), 1);
        assert!((chance(&[0.0, 0.0], 1) - 0.5).abs() < 1e-6);
        assert_eq!(chance(&[0.0], 5), 0.0);
    }

    #[test]
    fn a_repeating_phrase_is_a_loop() {
        assert!(looping(&[1, 2, 1, 2, 1, 2]));
        assert!(looping(&[9, 9, 9]));
        assert!(!looping(&[1, 2, 3, 1, 2]));
        assert!(!looping(&[]));
    }

    /** With the voice files present, Kokoro's speech is understood back as the
    same words, which checks the recognizer end to end. */
    #[test]
    fn spoken_words_are_understood_when_hearing_is_installed() {
        let config = VoiceConfig::built_in().expect("voice.toml is valid");
        if hearing_dir(&config).is_none() {
            return;
        }
        let mut speaker = crate::Engine::load().expect("the voice loads");
        let speech = speaker
            .speak("Please open the invoices folder.", "", 1.0)
            .expect("the line is spoken");
        let audio = resample(&speech.samples, speech.sample_rate, SAMPLE_RATE);
        let mut recognizer = Recognizer::load().expect("hearing loads");
        let understood = recognizer
            .understand(&audio)
            .expect("the line is understood");
        assert_eq!(understood.language, "en");
        let text = understood.text.to_lowercase();
        assert!(
            text.contains("open") && text.contains("invoice"),
            "heard {text:?}"
        );
        let silence = recognizer
            .understand(&vec![0.0; SAMPLE_RATE as usize])
            .expect("silence is handled");
        assert!(
            silence.text.is_empty(),
            "heard {:?} in silence",
            silence.text
        );
    }

    fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
        let length = (samples.len() as u64 * u64::from(to) / u64::from(from)) as usize;
        (0..length)
            .map(|index| {
                let at = index as f64 * f64::from(from) / f64::from(to);
                let low = at.floor() as usize;
                let high = (low + 1).min(samples.len() - 1);
                let blend = (at - low as f64) as f32;
                samples[low] * (1.0 - blend) + samples[high] * blend
            })
            .collect()
    }
}
