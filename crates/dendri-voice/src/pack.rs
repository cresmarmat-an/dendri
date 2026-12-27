/*!
    A voice pack: one style vector per possible phrase length, as little-endian
    32-bit floats. The model reads the row for the number of phonemes it says.
*/

use crate::VoiceError;

/// Numbers in one style vector.
pub const STYLE_WIDTH: usize = 256;

pub struct Pack {
    styles: Vec<f32>,
}

impl Pack {
    /// Reads a pack that must cover phrases of up to `max_tokens` phonemes.
    pub fn read(name: &str, bytes: &[u8], max_tokens: usize) -> Result<Self, VoiceError> {
        let damaged = || VoiceError::Pack(name.to_owned());
        let (rows, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty()
            || rows.len() % STYLE_WIDTH != 0
            || rows.len() / STYLE_WIDTH < max_tokens
        {
            return Err(damaged());
        }
        let styles: Vec<f32> = rows.iter().map(|&row| f32::from_le_bytes(row)).collect();
        if styles.iter().any(|value| !value.is_finite()) {
            return Err(damaged());
        }
        Ok(Self { styles })
    }

    /// The style for a phrase of `tokens` phonemes, at least one.
    pub fn style(&self, tokens: usize) -> &[f32] {
        let rows = self.styles.len() / STYLE_WIDTH;
        let row = tokens.clamp(1, rows) - 1;
        &self.styles[row * STYLE_WIDTH..(row + 1) * STYLE_WIDTH]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(rows: usize) -> Vec<u8> {
        (0..rows * STYLE_WIDTH)
            .flat_map(|index| (index as f32).to_le_bytes())
            .collect()
    }

    #[test]
    fn rows_are_picked_by_phrase_length() {
        let pack = Pack::read("test", &bytes(3), 3).expect("a whole pack");
        assert_eq!(pack.style(1)[0], 0.0);
        assert_eq!(pack.style(2)[0], STYLE_WIDTH as f32);
        assert_eq!(pack.style(99)[0], (2 * STYLE_WIDTH) as f32);
        assert_eq!(pack.style(0)[0], 0.0);
    }

    #[test]
    fn short_or_broken_packs_are_refused() {
        assert!(Pack::read("test", &bytes(2), 3).is_err());
        assert!(Pack::read("test", &[0, 0, 0], 1).is_err());
    }

    /// With the voice files present, every voice in voice.toml has its pack.
    #[test]
    fn every_built_in_pack_is_whole() {
        let config = crate::VoiceConfig::built_in().expect("voice.toml is valid");
        let Some(dir) = crate::voice_dir(&config) else {
            return;
        };
        for voice in &config.voices {
            let bytes = std::fs::read(dir.join(&voice.file)).expect("the pack was built");
            Pack::read(&voice.file, &bytes, config.model.max_tokens).expect("the pack is whole");
        }
    }
}
