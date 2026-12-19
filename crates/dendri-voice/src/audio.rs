//! Trimming, pauses and WAV encoding for the model's audio.

/// Window and step for measuring loudness when trimming silence.
const FRAME: usize = 2048;
const HOP: usize = 512;
/// Anything this many decibels below the loudest moment counts as silence.
const SILENCE_DB: f32 = 60.0;

/// Cuts the quiet lead-in and tail the model leaves around each phrase.
pub fn trim(samples: &[f32]) -> &[f32] {
    if samples.len() <= FRAME {
        return samples;
    }
    let loudness: Vec<f32> = (0..=(samples.len() - FRAME) / HOP)
        .map(|frame| {
            let window = &samples[frame * HOP..frame * HOP + FRAME];
            (window.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt()
        })
        .collect();
    let loudest = loudness.iter().copied().fold(0.0, f32::max);
    if loudest <= 0.0 {
        return &samples[..0];
    }
    let floor = loudest * 10_f32.powf(-SILENCE_DB / 20.0);
    let first = loudness
        .iter()
        .position(|&level| level > floor)
        .unwrap_or(0);
    let last = loudness
        .iter()
        .rposition(|&level| level > floor)
        .unwrap_or(0);
    let start = first * HOP;
    let end = ((last + 1) * HOP + FRAME).min(samples.len());
    &samples[start..end]
}

/// Silence of `seconds` at `rate`.
pub fn pause(seconds: f32, rate: u32) -> impl Iterator<Item = f32> {
    let count = (seconds.max(0.0) * rate as f32).round() as usize;
    std::iter::repeat_n(0.0, count)
}

/// Mono 16-bit PCM WAV bytes, ready to play.
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    const HEADER: usize = 44;
    let data_len = samples.len() * 2;
    let mut bytes = Vec::with_capacity(HEADER + data_len);
    let riff_len = u32::try_from(HEADER - 8 + data_len).unwrap_or(u32::MAX);
    let data_len = u32::try_from(data_len).unwrap_or(u32::MAX);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&riff_len.to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    // PCM, one channel.
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let level = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&level.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_around_sound_is_cut() {
        let mut samples = vec![0.0; 10_000];
        samples.extend((0..4_000).map(|index| (index as f32 * 0.05).sin() * 0.5));
        samples.extend(vec![0.0; 10_000]);
        let trimmed = trim(&samples);
        assert!(trimmed.len() < samples.len());
        assert!(trimmed.len() >= 4_000);
        assert!(trim(&vec![0.0; 9_000]).is_empty());
        assert_eq!(trim(&[0.1; 10]).len(), 10);
    }

    #[test]
    fn wav_has_a_valid_header() {
        let bytes = wav(&[0.0, 1.0, -1.0, 2.0], 24_000);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + 8);
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            24_000
        );
        assert_eq!(i16::from_le_bytes([bytes[46], bytes[47]]), i16::MAX);
        assert_eq!(i16::from_le_bytes([bytes[50], bytes[51]]), i16::MAX);
        assert_eq!(pause(0.5, 10).count(), 5);
    }
}
