/*!
    Speaking text with the Kokoro model. An `Engine` holds the loaded model,
    the dictionaries and the voice packs; `speak` turns a line into audio.

    The model takes at most `max_tokens` phonemes at once, so longer text is cut
    at sentence ends, then at commas, then between words, and the parts are
    joined with the pause their punctuation calls for.
*/

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ort::session::Session;
use ort::value::Tensor;

use crate::audio;
use crate::config::{VoiceConfig, VoiceEntry};
use crate::g2p::{Accent, Lexicon, Phonemizer};
use crate::pack::{Pack, STYLE_WIDTH};
use crate::runtime::{self, Purpose};
use crate::VoiceError;

/// Overrides where the voice files are, for development.
const DIR_VARIABLE: &str = "DENDRI_VOICE_DIR";
/// The voice folder's name beside the app.
const DIR_NAME: &str = "voice";
/// Marks that end a sentence, and marks that only pause it.
const SENTENCE_ENDS: &str = ".!?…";
const CLAUSE_ENDS: &str = ",;:\u{2014}";
/// The slowest and fastest pace the model speaks well at.
const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// Model input and output names.
const TOKENS_INPUT: &str = "tokens";
const STYLE_INPUT: &str = "style";
const SPEED_INPUT: &str = "speed";
/// The token that pads both ends of every phrase.
const PAD: i64 = 0;

/// One line of speech.
pub struct Speech {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub struct Engine {
    config: VoiceConfig,
    dir: PathBuf,
    session: Session,
    vocab: HashMap<char, i64>,
    /// The dictionaries of each accent spoken so far: about a tenth of a second to read each.
    phonemizers: HashMap<Accent, Phonemizer>,
    packs: HashMap<String, Pack>,
}

/** The folder holding the voice files: the one `DENDRI_VOICE_DIR` names, the
`voice` folder beside the app, or in a debug build the repository's
`assets/voice`. None when none of them has the model. */
pub fn voice_dir(config: &VoiceConfig) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os(DIR_VARIABLE) {
        candidates.push(PathBuf::from(dir));
    }
    if let Some(app_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        candidates.push(app_dir.join(DIR_NAME));
    }
    if cfg!(debug_assertions) {
        candidates.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/voice"
        )));
    }
    candidates.into_iter().find(|dir| {
        dir.join(&config.model.file).is_file() && dir.join(&config.runtime().library).is_file()
    })
}

impl Engine {
    /// Loads the model and dictionaries from the voice folder.
    pub fn load() -> Result<Self, VoiceError> {
        let config = VoiceConfig::built_in()?;
        let dir = voice_dir(&config).ok_or(VoiceError::NotInstalled)?;
        Self::load_from(config, dir)
    }

    fn load_from(config: VoiceConfig, dir: PathBuf) -> Result<Self, VoiceError> {
        let _working = runtime::working()?;
        let model = dir.join(&config.model.file);
        let session = runtime::open(&config, &dir, &model, Purpose::Speaking)?;
        let vocab = parse_vocab(&read_text(&dir, &config.lexicon.vocab)?)?;
        tracing::info!(dir = %dir.display(), "Dendri's voice is ready");
        Ok(Self {
            config,
            dir,
            session,
            vocab,
            phonemizers: HashMap::new(),
            packs: HashMap::new(),
        })
    }

    pub fn config(&self) -> &VoiceConfig {
        &self.config
    }

    /// Reads what the voice with `voice_id` needs, so its first line does not wait for it.
    pub fn get_ready(&mut self, voice_id: &str) -> Result<(), VoiceError> {
        let voice = self.voice(voice_id);
        self.load_pack(&voice)?;
        self.phonemizer(voice.accent).map(|_| ())
    }

    /// The voice with `voice_id`, or the default one when there is none.
    fn voice(&self, voice_id: &str) -> VoiceEntry {
        self.config
            .voice(voice_id)
            .unwrap_or(&self.config.voices[0])
            .clone()
    }

    fn load_pack(&mut self, voice: &VoiceEntry) -> Result<(), VoiceError> {
        if self.packs.contains_key(&voice.id) {
            return Ok(());
        }
        let bytes =
            std::fs::read(self.dir.join(&voice.file)).map_err(|source| VoiceError::File {
                file: voice.file.clone(),
                source,
            })?;
        let pack = Pack::read(&voice.file, &bytes, self.config.model.max_tokens)?;
        self.packs.insert(voice.id.clone(), pack);
        Ok(())
    }

    /** Says `text` in the voice with `voice_id`, or the default voice when the id
    is unknown. `rate` multiplies the voice's own pace. */
    pub fn speak(&mut self, text: &str, voice_id: &str, rate: f32) -> Result<Speech, VoiceError> {
        let voice = self.voice(voice_id);
        let speed = (voice.speed * if rate.is_finite() { rate } else { 1.0 })
            .clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end());
        self.load_pack(&voice)?;
        let heard = self.phonemizer(voice.accent)?.phonemize(text);
        let phonemes: String = heard
            .chars()
            .filter(|c| self.vocab.contains_key(c))
            .collect();
        let rate_hz = self.config.model.sample_rate;
        let pauses = self.config.pauses;
        let mut samples = Vec::new();
        for phrase in split(&phonemes, self.config.model.max_tokens) {
            let tokens: Vec<i64> = phrase
                .chars()
                .filter_map(|c| self.vocab.get(&c).copied())
                .collect();
            if tokens.is_empty() {
                continue;
            }
            let style = self.packs[&voice.id].style(tokens.len()).to_vec();
            let said = self.run(tokens, style, speed)?;
            samples.extend_from_slice(audio::trim(&said));
            let rest = match phrase.trim_end().chars().last() {
                Some(c) if SENTENCE_ENDS.contains(c) => pauses.sentence,
                Some(c) if CLAUSE_ENDS.contains(c) => pauses.clause,
                _ => 0.0,
            };
            samples.extend(audio::pause(rest, rate_hz));
        }
        Ok(Speech {
            samples,
            sample_rate: rate_hz,
        })
    }

    fn phonemizer(&mut self, accent: Accent) -> Result<&Phonemizer, VoiceError> {
        if !self.phonemizers.contains_key(&accent) {
            let files = self.config.lexicon.dictionaries(accent);
            let gold = read_text(&self.dir, &files.gold)?;
            let silver = read_text(&self.dir, &files.silver)?;
            let lexicon = Lexicon::from_json(accent, &gold, &silver)?;
            self.phonemizers.insert(accent, Phonemizer::new(lexicon));
        }
        Ok(&self.phonemizers[&accent])
    }

    fn run(
        &mut self,
        tokens: Vec<i64>,
        style: Vec<f32>,
        speed: f32,
    ) -> Result<Vec<f32>, VoiceError> {
        let mut padded = Vec::with_capacity(tokens.len() + 2);
        padded.push(PAD);
        padded.extend(tokens);
        padded.push(PAD);
        let length = padded.len();
        let _working = runtime::working()?;
        let outputs = self.session.run(ort::inputs![
            TOKENS_INPUT => Tensor::from_array(([1_usize, length], padded))?,
            STYLE_INPUT => Tensor::from_array(([1_usize, STYLE_WIDTH], style))?,
            SPEED_INPUT => Tensor::from_array(([1_usize], vec![speed]))?,
        ])?;
        let (_, audio) = outputs[0].try_extract_tensor::<f32>()?;
        Ok(audio.to_vec())
    }
}

fn read_text(dir: &Path, file: &str) -> Result<String, VoiceError> {
    std::fs::read_to_string(dir.join(file)).map_err(|source| VoiceError::File {
        file: file.to_owned(),
        source,
    })
}

fn parse_vocab(text: &str) -> Result<HashMap<char, i64>, VoiceError> {
    let raw: HashMap<String, i64> =
        serde_json::from_str(text).map_err(|error| VoiceError::Config(error.to_string()))?;
    raw.into_iter()
        .map(|(symbol, id)| {
            let mut chars = symbol.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok((c, id)),
                _ => Err(VoiceError::Config(format!(
                    "the vocabulary entry {symbol:?} is not one character"
                ))),
            }
        })
        .collect()
}

/** Cuts phonemes into phrases of at most `limit` characters, at sentence ends
where it can, then at clause marks, then at spaces, and only mid-word as a
last resort. */
fn split(phonemes: &str, limit: usize) -> Vec<String> {
    let mut phrases = Vec::new();
    let mut rest: Vec<char> = phonemes.trim().chars().collect();
    while !rest.is_empty() {
        if rest.len() <= limit {
            phrases.push(rest.iter().collect::<String>());
            break;
        }
        let window = &rest[..limit];
        let cut = last_cut(window, SENTENCE_ENDS)
            .or_else(|| last_cut(window, CLAUSE_ENDS))
            .or_else(|| window.iter().rposition(|&c| c == ' '))
            .map_or(limit, |at| at + 1);
        let phrase: String = rest[..cut].iter().collect();
        if !phrase.trim().is_empty() {
            phrases.push(phrase.trim().to_owned());
        }
        rest = rest[cut..]
            .iter()
            .copied()
            .skip_while(|c| *c == ' ')
            .collect();
    }
    phrases
}

fn last_cut(window: &[char], marks: &str) -> Option<usize> {
    window.iter().rposition(|&c| marks.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_phonemes_are_cut_at_the_best_place() {
        assert_eq!(split("ab. cd, ef gh", 100), ["ab. cd, ef gh"]);
        assert_eq!(split("ab. cd, ef gh", 8), ["ab.", "cd,", "ef gh"]);
        assert_eq!(split("abcdefgh", 3), ["abc", "def", "gh"]);
        assert!(split("   ", 3).is_empty());
    }

    #[test]
    fn the_vocabulary_reads_one_symbol_per_id() {
        let vocab = parse_vocab(r#"{"a": 1, "ˈ": 2}"#).expect("valid vocabulary");
        assert_eq!(vocab[&'ˈ'], 2);
        assert!(parse_vocab(r#"{"ab": 1}"#).is_err());
    }

    /** With the voice files present (`DENDRI_VOICE_DIR`, or fetched into the
    repository by tools/voice/fetch.py), a line becomes a few seconds of sound. */
    #[test]
    fn a_line_becomes_speech_when_the_voice_is_installed() {
        let config = VoiceConfig::built_in().expect("voice.toml is valid");
        let Some(dir) = voice_dir(&config) else {
            return;
        };
        let mut engine = Engine::load_from(config, dir).expect("the voice loads");
        let speech = engine
            .speak("Hi! I'm Dendri. I sorted your folder by date.", "", 1.0)
            .expect("the line is spoken");
        let seconds = speech.samples.len() as f32 / speech.sample_rate as f32;
        assert!((1.0..10.0).contains(&seconds), "{seconds} seconds");
        assert!(speech.samples.iter().any(|sample| sample.abs() > 0.05));
    }
}
