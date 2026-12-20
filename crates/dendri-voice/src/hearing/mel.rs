/*!
    Whisper's sound features: an 80-band log mel spectrogram of 30 seconds of 16 kHz
    audio, computed the way Whisper was trained (400-sample Hann window, 160-sample
    step, Slaney mel bands, log10, clipped 8 below the peak and scaled).
*/

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// The sample rate Whisper hears at.
pub const SAMPLE_RATE: u32 = 16_000;
/// Mel bands and frames in one 30 second window.
pub const BANDS: usize = 80;
pub const FRAMES: usize = 3000;
const WINDOW: usize = 400;
const STEP: usize = 160;
const BINS: usize = WINDOW / 2 + 1;
/// The quietest power counted, so silence has a finite logarithm.
const POWER_FLOOR: f32 = 1e-10;
/// Everything more than this far below the loudest band is raised to it.
const DYNAMIC_RANGE: f32 = 8.0;

pub struct Mel {
    filters: Vec<f32>,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
}

impl Mel {
    pub fn new() -> Self {
        let window = (0..WINDOW)
            .map(|index| {
                let phase = 2.0 * std::f32::consts::PI * index as f32 / WINDOW as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        Self {
            filters: filters(),
            window,
            fft: FftPlanner::new().plan_fft_forward(WINDOW),
        }
    }

    /** Features for up to 30 seconds of 16 kHz audio, band by band (80 rows of
    3000 frames). Longer audio is cut; shorter audio is padded with silence. */
    pub fn features(&self, audio: &[f32]) -> Vec<f32> {
        let samples = FRAMES * STEP;
        let audio = &audio[..audio.len().min(samples)];
        let padded = reflect_pad(audio, samples, WINDOW / 2);
        let mut powers = vec![0.0_f32; BANDS * FRAMES];
        let mut buffer = vec![Complex::new(0.0, 0.0); WINDOW];
        // Frames past the audio see only silence, so their power stays zero.
        let heard_frames = ((audio.len() + WINDOW) / STEP + 1).min(FRAMES);
        for frame in 0..heard_frames {
            let start = frame * STEP;
            for (slot, (sample, weight)) in buffer
                .iter_mut()
                .zip(padded[start..start + WINDOW].iter().zip(&self.window))
            {
                *slot = Complex::new(sample * weight, 0.0);
            }
            self.fft.process(&mut buffer);
            for band in 0..BANDS {
                let row = &self.filters[band * BINS..(band + 1) * BINS];
                let power: f32 = row
                    .iter()
                    .zip(&buffer[..BINS])
                    .map(|(weight, value)| weight * value.norm_sqr())
                    .sum();
                powers[band * FRAMES + frame] = power;
            }
        }
        let mut logs: Vec<f32> = powers
            .into_iter()
            .map(|power| power.max(POWER_FLOOR).log10())
            .collect();
        let loudest = logs.iter().copied().fold(f32::MIN, f32::max);
        for value in &mut logs {
            *value = ((*value).max(loudest - DYNAMIC_RANGE) + 4.0) / 4.0;
        }
        logs
    }
}

/// The audio padded with silence to `length`, then mirrored by `edge` at both ends.
fn reflect_pad(audio: &[f32], length: usize, edge: usize) -> Vec<f32> {
    let mut body = audio.to_vec();
    body.resize(length, 0.0);
    let mut padded = Vec::with_capacity(length + 2 * edge);
    padded.extend((1..=edge).rev().map(|offset| body[offset]));
    padded.extend_from_slice(&body);
    padded.extend((1..=edge).map(|offset| body[length - 1 - offset]));
    padded
}

fn hz_to_mel(hz: f32) -> f32 {
    let (linear_end, log_step) = slaney();
    if hz >= 1000.0 {
        linear_end + (hz / 1000.0).ln() / log_step
    } else {
        hz / (200.0 / 3.0)
    }
}

fn mel_to_hz(mel: f32) -> f32 {
    let (linear_end, log_step) = slaney();
    if mel >= linear_end {
        1000.0 * (log_step * (mel - linear_end)).exp()
    } else {
        mel * (200.0 / 3.0)
    }
}

/// Where the Slaney scale turns logarithmic, and its step there.
fn slaney() -> (f32, f32) {
    (1000.0 / (200.0 / 3.0), 6.4_f32.ln() / 27.0)
}

/// Triangular mel filters over the FFT bins, normalized by band width, band by band.
fn filters() -> Vec<f32> {
    let nyquist = SAMPLE_RATE as f32 / 2.0;
    let bin_hz: Vec<f32> = (0..BINS)
        .map(|bin| bin as f32 * nyquist / (BINS - 1) as f32)
        .collect();
    let top = hz_to_mel(nyquist);
    let edges: Vec<f32> = (0..BANDS + 2)
        .map(|index| mel_to_hz(top * index as f32 / (BANDS + 1) as f32))
        .collect();
    let mut weights = vec![0.0; BANDS * BINS];
    for band in 0..BANDS {
        let (low, center, high) = (edges[band], edges[band + 1], edges[band + 2]);
        let scale = 2.0 / (high - low);
        for (bin, hz) in bin_hz.iter().enumerate() {
            let rising = (hz - low) / (center - low);
            let falling = (high - hz) / (high - center);
            weights[band * BINS + bin] = rising.min(falling).max(0.0) * scale;
        }
    }
    weights
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_flat_and_the_shape_is_whisper_s() {
        let features = Mel::new().features(&[]);
        assert_eq!(features.len(), BANDS * FRAMES);
        assert!(features
            .iter()
            .all(|&value| (value - features[0]).abs() < 1e-6));
    }

    #[test]
    fn a_tone_lights_up_its_band_only_where_it_plays() {
        let tone: Vec<f32> = (0..SAMPLE_RATE as usize)
            .map(|index| {
                (2.0 * std::f32::consts::PI * 440.0 * index as f32 / SAMPLE_RATE as f32).sin()
            })
            .collect();
        let features = Mel::new().features(&tone);
        let band_at = |band: usize, frame: usize| features[band * FRAMES + frame];
        let loudest_band = (0..BANDS)
            .max_by(|&a, &b| band_at(a, 50).total_cmp(&band_at(b, 50)))
            .unwrap_or(0);
        let center = mel_to_hz(
            hz_to_mel(SAMPLE_RATE as f32 / 2.0) * (loudest_band + 1) as f32 / (BANDS + 1) as f32,
        );
        assert!(
            (300.0..600.0).contains(&center),
            "loudest band centers on {center} Hz"
        );
        assert!(band_at(loudest_band, 50) > band_at(loudest_band, 2000));
    }

    #[test]
    fn the_mel_scale_round_trips() {
        for hz in [0.0, 440.0, 1000.0, 4000.0, 8000.0] {
            assert!((mel_to_hz(hz_to_mel(hz)) - hz).abs() < 0.01 * hz.max(1.0));
        }
    }
}
