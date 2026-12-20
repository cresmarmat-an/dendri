/*!
    Finds stretches of speech in recorded sound, so Dendri's recognizer is handed
    each phrase once the speaker pauses. A moment counts as speech when it is
    clearly louder than the background, which is measured as it goes, so a fan
    or a noisy room does not count as talking.
*/

/// Length of one measured moment, in samples at 16 kHz: 30 milliseconds.
const MOMENT: usize = 480;
/// How fast the background level rises toward quiet moments, per moment.
const BACKGROUND_FOLLOW: f32 = 0.05;
/** How fast it rises toward moments counted as speech, so a steady loud noise is
learned within seconds while real speech, which keeps dipping, is not. */
const BACKGROUND_CREEP: f32 = 0.002;

/// When a stretch starts and ends, in seconds, with the loudness rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchRules {
    pub sample_rate: u32,
    pub quiet_level: f32,
    pub speech_over_background: f32,
    pub shortest_speech: f32,
    pub phrase_pause: f32,
    pub lead_in: f32,
    pub longest_stretch: f32,
}

impl StretchRules {
    fn moments(&self, seconds: f32) -> usize {
        (seconds.max(0.0) * self.sample_rate as f32 / MOMENT as f32).ceil() as usize
    }
}

/// Splits a stream of samples into stretches of speech.
pub struct Stretches {
    rules: StretchRules,
    /// Samples not yet a whole moment.
    pending: Vec<f32>,
    /// Recent quiet moments kept as lead-in.
    lead: Vec<Vec<f32>>,
    /// The stretch being collected.
    stretch: Vec<f32>,
    speech_moments: usize,
    quiet_run: usize,
    talking: bool,
    background: Option<f32>,
    /// Whether any speech was heard since listening began.
    heard_speech: bool,
}

impl Stretches {
    pub fn new(rules: StretchRules) -> Self {
        Self {
            rules,
            pending: Vec::new(),
            lead: Vec::new(),
            stretch: Vec::new(),
            speech_moments: 0,
            quiet_run: 0,
            talking: false,
            background: None,
            heard_speech: false,
        }
    }

    /// Whether any speech was heard so far.
    pub fn heard_speech(&self) -> bool {
        self.heard_speech
    }

    /// Whether a stretch of speech is being collected right now.
    pub fn talking(&self) -> bool {
        self.talking
    }

    /// Takes new samples and returns every stretch that a pause has ended.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        self.pending.extend_from_slice(samples);
        let mut ended = Vec::new();
        let whole = self.pending.len() / MOMENT * MOMENT;
        let moments: Vec<Vec<f32>> = self
            .pending
            .drain(..whole)
            .collect::<Vec<_>>()
            .chunks(MOMENT)
            .map(<[f32]>::to_vec)
            .collect();
        for moment in moments {
            if let Some(stretch) = self.moment(moment) {
                ended.push(stretch);
            }
        }
        ended
    }

    /// Ends listening and returns the stretch still being collected, if it held speech.
    pub fn finish(&mut self) -> Option<Vec<f32>> {
        let rest = std::mem::take(&mut self.pending);
        if self.talking {
            self.stretch.extend(rest);
        }
        self.close()
    }

    fn moment(&mut self, moment: Vec<f32>) -> Option<Vec<f32>> {
        let level = loudness(&moment);
        // The first moment may already be speech, so the background starts no louder than quiet.
        let background = *self
            .background
            .get_or_insert(level.min(self.rules.quiet_level));
        let threshold = self
            .rules
            .quiet_level
            .max(background * self.rules.speech_over_background);
        let speech = level > threshold;
        // The background drops at once to a quieter moment and rises slowly.
        let follow = if speech {
            BACKGROUND_CREEP
        } else {
            BACKGROUND_FOLLOW
        };
        self.background = Some(if level < background {
            level
        } else {
            background + (level - background) * follow
        });
        if !self.talking {
            if speech {
                self.talking = true;
                self.stretch = self.lead.drain(..).flatten().collect();
                self.speech_moments = 1;
                self.quiet_run = 0;
                self.stretch.extend(moment);
            } else {
                self.lead.push(moment);
                let keep = self.rules.moments(self.rules.lead_in);
                if self.lead.len() > keep {
                    let extra = self.lead.len() - keep;
                    self.lead.drain(..extra);
                }
            }
            return None;
        }
        self.stretch.extend(moment);
        if speech {
            self.speech_moments += 1;
            self.quiet_run = 0;
        } else {
            self.quiet_run += 1;
        }
        let paused = self.quiet_run >= self.rules.moments(self.rules.phrase_pause);
        let too_long =
            self.stretch.len() as f32 >= self.rules.longest_stretch * self.rules.sample_rate as f32;
        if paused || too_long {
            return self.close();
        }
        None
    }

    /// Ends the current stretch; it is kept only if it held enough speech.
    fn close(&mut self) -> Option<Vec<f32>> {
        let was_talking = std::mem::replace(&mut self.talking, false);
        let stretch = std::mem::take(&mut self.stretch);
        let speech = std::mem::replace(&mut self.speech_moments, 0);
        self.quiet_run = 0;
        if !was_talking || speech < self.rules.moments(self.rules.shortest_speech) {
            return None;
        }
        self.heard_speech = true;
        Some(stretch)
    }
}

/// The root mean square level of a moment, 0 to 1.
fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: StretchRules = StretchRules {
        sample_rate: 16_000,
        quiet_level: 0.01,
        speech_over_background: 3.0,
        shortest_speech: 0.25,
        phrase_pause: 0.6,
        lead_in: 0.3,
        longest_stretch: 25.0,
    };

    fn quiet(seconds: f32) -> Vec<f32> {
        vec![0.001; (seconds * 16_000.0) as usize]
    }

    fn talk(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize)
            .map(|index| (index as f32 * 0.07).sin() * 0.3)
            .collect()
    }

    #[test]
    fn a_pause_ends_a_stretch_with_its_lead_in() {
        let mut stretches = Stretches::new(RULES);
        assert!(stretches.push(&quiet(1.0)).is_empty());
        assert!(stretches.push(&talk(1.0)).is_empty());
        let ended = stretches.push(&quiet(1.0));
        assert_eq!(ended.len(), 1);
        let seconds = ended[0].len() as f32 / 16_000.0;
        assert!((1.5..2.1).contains(&seconds), "{seconds} seconds");
        assert!(stretches.heard_speech());
        assert_eq!(stretches.finish(), None);
    }

    #[test]
    fn clicks_and_steady_noise_are_not_speech() {
        let mut stretches = Stretches::new(RULES);
        let mut sound = quiet(0.5);
        sound.extend(talk(0.06));
        sound.extend(quiet(1.0));
        assert!(stretches.push(&sound).is_empty());
        let hum: Vec<f32> = (0..32_000)
            .map(|index| (index as f32 * 0.07).sin() * 0.02)
            .collect();
        assert!(Stretches::new(RULES).push(&hum).is_empty());
        assert!(!stretches.heard_speech());
    }

    #[test]
    fn finishing_mid_sentence_keeps_what_was_said() {
        let mut stretches = Stretches::new(RULES);
        stretches.push(&quiet(0.3));
        stretches.push(&talk(0.8));
        let last = stretches.finish().expect("the unfinished stretch is kept");
        assert!(last.len() >= 12_000);
    }

    #[test]
    fn a_long_speech_is_cut() {
        let rules = StretchRules {
            longest_stretch: 2.0,
            ..RULES
        };
        let mut stretches = Stretches::new(rules);
        let ended = stretches.push(&talk(5.0));
        assert_eq!(ended.len(), 2);
    }
}
