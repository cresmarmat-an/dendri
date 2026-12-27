/*!
    Dendri's own voice and hearing, which run offline with nothing to install.
    English text becomes phonemes through the pronunciation dictionaries the
    Kokoro model was trained with, and the Kokoro model (Apache-2.0) turns them
    into speech. Whisper base (MIT) turns speech back into text, or Whisper small
    when the user downloads it. Both run through
    ONNX Runtime (MIT).

    Every file they need, and every voice Dendri offers, is listed once in
    `assets/voice/voice.toml`. The large files, the models and the runtime, are
    downloaded when Dendri is built and sit in a `voice` folder beside the app.
*/

mod audio;
mod config;
mod engine;
#[cfg(test)]
mod every_voice;
pub mod g2p;
pub mod hearing;
mod pack;
mod runtime;

pub use audio::wav;
pub use config::{Hearing, LargerHearing, VoiceConfig, VoiceEntry};
pub use engine::{voice_dir, Engine, Speech};
pub use runtime::close;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("the voice settings are invalid: {0}")]
    Config(String),
    #[error("Dendri's voice files are not installed")]
    NotInstalled,
    #[error("could not read {file}: {source}")]
    File {
        file: String,
        #[source]
        source: std::io::Error,
    },
    #[error("the voice pack {0} is damaged")]
    Pack(String),
    #[error("the speech model failed: {0}")]
    Model(String),
    #[error("Dendri is closing")]
    Closed,
}

impl From<ort::Error> for VoiceError {
    fn from(error: ort::Error) -> Self {
        Self::Model(error.to_string())
    }
}
