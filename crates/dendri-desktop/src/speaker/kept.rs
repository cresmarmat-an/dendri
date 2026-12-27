/*!
    Short lines made before, such as "Done." or a question Dendri often asks, so
    saying them again starts at once. They are let go together with the voice.
*/

use std::collections::VecDeque;
use std::time::Duration;

use super::{Delivery, Sound};

/// Most lines kept, about a megabyte for five of them.
const MOST_LINES: usize = 24;
/// Longest line kept, in characters: longer ones are rarely said twice.
const LONGEST_LINE: usize = 60;

/// Lines and their sound, the one said last at the end.
#[derive(Default)]
pub struct KeptLines(VecDeque<Kept>);

struct Kept {
    text: String,
    voice: String,
    rate: f64,
    sound: Sound,
}

impl KeptLines {
    /// The sound of `text` in this delivery, if it was made before.
    pub fn get(&mut self, text: &str, delivery: &Delivery) -> Option<Sound> {
        let at = self.0.iter().position(|kept| {
            kept.text == text && kept.voice == delivery.voice && kept.rate == delivery.rate
        })?;
        let kept = self.0.remove(at)?;
        let sound = kept.sound.clone();
        self.0.push_back(kept);
        Some(sound)
    }

    pub fn keep(&mut self, text: &str, delivery: &Delivery, sound: &Sound) {
        if text.chars().count() > LONGEST_LINE {
            return;
        }
        if self.0.len() >= MOST_LINES {
            self.0.pop_front();
        }
        self.0.push_back(Kept {
            text: text.to_owned(),
            voice: delivery.voice.clone(),
            rate: delivery.rate,
            sound: Sound {
                making: Duration::ZERO,
                ..sound.clone()
            },
        });
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::sound_for_tests as sound;

    #[test]
    fn a_line_comes_back_only_for_the_same_voice_and_pace() {
        let mut kept = KeptLines::default();
        let usual = Delivery::default();
        kept.keep("Done.", &usual, &sound(10, 24_000, 500));
        let again = kept.get("Done.", &usual).expect("it is kept");
        assert_eq!(again.samples.len(), 10);
        assert!(again.making.is_zero(), "it took no time to make again");
        let louder = Delivery {
            volume: 0.5,
            ..usual.clone()
        };
        assert!(kept.get("Done.", &louder).is_some());
        for other in [
            Delivery {
                rate: 1.5,
                ..usual.clone()
            },
            Delivery {
                voice: "dendri:other".into(),
                ..usual.clone()
            },
        ] {
            assert!(kept.get("Done.", &other).is_none());
        }
        kept.clear();
        assert!(kept.get("Done.", &usual).is_none());
    }

    #[test]
    fn the_line_not_said_for_longest_makes_room_and_long_ones_are_not_kept() {
        let mut kept = KeptLines::default();
        let usual = Delivery::default();
        for index in 0..MOST_LINES {
            kept.keep(&format!("Line {index}."), &usual, &sound(1, 24_000, 1));
        }
        assert!(kept.get("Line 0.", &usual).is_some());
        kept.keep("One more.", &usual, &sound(1, 24_000, 1));
        assert!(kept.get("Line 1.", &usual).is_none());
        assert!(kept.get("Line 0.", &usual).is_some());
        let long = "word ".repeat(20);
        kept.keep(&long, &usual, &sound(1, 24_000, 1));
        assert!(kept.get(&long, &usual).is_none());
    }
}
