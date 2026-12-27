//! Reads the sound files Windows' voices make.

/// Mono samples of a WAV file, -1 to 1, and their rate. Reads 16-bit and float sound.
pub fn decode_wav(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = bytes.get(at + 8..(at + 8).saturating_add(size).min(bytes.len()))?;
        if id == b"fmt " && body.len() >= 16 {
            let word = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
            format = Some((word(0), word(2), rate, word(14)));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = format?;
            let channels = usize::from(channels.max(1));
            let values: Vec<f32> = match bits {
                16 => body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| f32::from(i16::from_le_bytes(pair)) / 32_768.0)
                    .collect(),
                32 if tag != 1 => body
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&four| f32::from_le_bytes(four))
                    .collect(),
                _ => return None,
            };
            let mono = values
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32)
                .collect();
            return Some((mono, rate));
        }
        at += 8 + size + size % 2;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_files_are_read_as_mono_samples() {
        let mut wav = dendri_voice::wav(&[0.5, -0.5, 0.0], 24_000);
        let (samples, rate) = decode_wav(&wav).expect("Dendri's own WAV reads");
        assert_eq!(rate, 24_000);
        assert_eq!(samples.len(), 3);
        assert!((samples[0] - 0.5).abs() < 0.01 && (samples[1] + 0.5).abs() < 0.01);
        wav[0] = b'X';
        assert_eq!(decode_wav(&wav), None);
        assert_eq!(decode_wav(b"RIFF"), None);
        let mut stereo = Vec::new();
        stereo.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        stereo.extend_from_slice(&16_u32.to_le_bytes());
        for value in [1_u16, 2] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        stereo.extend_from_slice(&16_000_u32.to_le_bytes());
        stereo.extend_from_slice(&64_000_u32.to_le_bytes());
        for value in [4_u16, 16] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        stereo.extend_from_slice(b"data");
        stereo.extend_from_slice(&4_u32.to_le_bytes());
        for value in [16_384_i16, 0] {
            stereo.extend_from_slice(&value.to_le_bytes());
        }
        let (mono, rate) = decode_wav(&stereo).expect("16-bit stereo reads");
        assert_eq!(rate, 16_000);
        assert_eq!(mono, [0.25]);
    }
}
