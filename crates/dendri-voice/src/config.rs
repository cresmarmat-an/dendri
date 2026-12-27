//! What `assets/voice/voice.toml` says about the voice's files and voices.

use serde::Deserialize;

use crate::g2p::Accent;
use crate::VoiceError;

/// The voice description built into Dendri.
const BUILT_IN: &str = include_str!("../../../assets/voice/voice.toml");

#[derive(Debug, Clone, Deserialize)]
pub struct VoiceConfig {
    pub model: Model,
    pub runtime: Runtimes,
    pub lexicon: Lexicon,
    pub hearing: Hearing,
    pub pauses: Pauses,
    pub voices: Vec<VoiceEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Model {
    pub file: String,
    pub sample_rate: u32,
    pub max_tokens: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Runtimes {
    pub windows: Runtime,
    pub linux: Runtime,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Runtime {
    /// The library file Dendri loads from the voice folder.
    pub library: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Lexicon {
    /// Which number the model gives each sound.
    pub vocab: String,
    pub american: Dictionaries,
    pub british: Dictionaries,
}

/// The dictionaries of one accent: checked words, then the many more that are not.
#[derive(Debug, Clone, Deserialize)]
pub struct Dictionaries {
    pub gold: String,
    pub silver: String,
}

impl Lexicon {
    pub fn dictionaries(&self, accent: Accent) -> &Dictionaries {
        match accent {
            Accent::American => &self.american,
            Accent::British => &self.british,
        }
    }
}

/// The speech recognizer's files and how it listens.
#[derive(Debug, Clone, Deserialize)]
pub struct Hearing {
    pub encoder: String,
    pub decoder: String,
    pub tokens: String,
    /// Whisper's codes for the languages Dendri listens for.
    pub languages: Vec<String>,
    pub max_tokens: usize,
    /// Above this chance of no speech, a stretch is dropped.
    pub no_speech: f32,
    /// Sound level, 0 to 1, below which a moment is silence.
    pub quiet_level: f32,
    /// How many times louder than the background speech must be.
    pub speech_over_background: f32,
    /// Seconds of speech below which a stretch is dropped.
    pub shortest_speech: f32,
    /// Seconds of pause that end a stretch.
    pub phrase_pause: f32,
    /// Seconds kept from before speech starts.
    pub lead_in: f32,
    /// Seconds after which a stretch is cut and understood.
    pub longest_stretch: f32,
    /// A larger recognizer the user may download, which hears more languages better.
    pub larger: Option<LargerHearing>,
}

/** The larger recognizer's own encoder and decoder, downloaded on request; it
shares the word table with the built-in one. */
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LargerHearing {
    /// Name to show, such as "Whisper small".
    pub name: String,
    pub encoder: String,
    pub encoder_sha256: String,
    pub encoder_bytes: u64,
    pub decoder: String,
    pub decoder_sha256: String,
    pub decoder_bytes: u64,
}

impl LargerHearing {
    /// Each file with its SHA-256 and size in bytes.
    pub fn files(&self) -> [(&str, &str, u64); 2] {
        [
            (&self.encoder, &self.encoder_sha256, self.encoder_bytes),
            (&self.decoder, &self.decoder_sha256, self.decoder_bytes),
        ]
    }

    /// Bytes to download in all.
    pub fn bytes(&self) -> u64 {
        self.encoder_bytes + self.decoder_bytes
    }
}

/// Silence after punctuation, in seconds.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Pauses {
    pub sentence: f32,
    pub clause: f32,
}

/// One voice Dendri offers.
#[derive(Debug, Clone, Deserialize)]
pub struct VoiceEntry {
    /// Stable id to store in settings.
    pub id: String,
    /// Name to show.
    pub name: String,
    /// The heading it is listed under, such as "British women".
    pub group: String,
    /// A word or two on how it sounds.
    pub about: String,
    pub accent: Accent,
    /// The voice pack in the voice folder.
    pub file: String,
    /// The voice's natural pace; the user's rate multiplies it.
    pub speed: f32,
}

impl VoiceConfig {
    pub fn built_in() -> Result<Self, VoiceError> {
        Self::parse(BUILT_IN)
    }

    fn parse(text: &str) -> Result<Self, VoiceError> {
        let config: Self =
            toml::from_str(text).map_err(|error| VoiceError::Config(error.to_string()))?;
        if config.voices.is_empty() {
            return Err(VoiceError::Config("voice.toml lists no voices".into()));
        }
        if config.hearing.languages.is_empty() || config.hearing.max_tokens == 0 {
            return Err(VoiceError::Config(
                "hearing needs at least one language and a token limit".into(),
            ));
        }
        if config.model.max_tokens == 0 || config.model.sample_rate == 0 {
            return Err(VoiceError::Config(
                "the model's token limit and sample rate must be above zero".into(),
            ));
        }
        Ok(config)
    }

    /// The runtime for the system Dendri was built for.
    pub fn runtime(&self) -> &Runtime {
        if cfg!(windows) {
            &self.runtime.windows
        } else {
            &self.runtime.linux
        }
    }

    pub fn voice(&self, id: &str) -> Option<&VoiceEntry> {
        self.voices.iter().find(|voice| voice.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_description_reads_and_has_a_default_voice() {
        let config = VoiceConfig::built_in().expect("voice.toml is valid");
        let first = &config.voices[0];
        assert!(config.voice(&first.id).is_some());
        assert!(first.speed > 0.0);
        assert!(config.model.max_tokens > 2);
    }

    #[test]
    fn a_description_without_voices_is_refused() {
        let text = BUILT_IN.split("[[voices]]").next().unwrap_or_default();
        assert!(VoiceConfig::parse(text).is_err());
    }
}
