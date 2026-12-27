/*!
    How fast the voice is made on this computer, learned from recent lines, and
    so whether playing can start now or would run out before the next line.
*/

use super::Sound;

/// Seconds of making and of sound a line is expected to take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// Seconds spent making one second of sound; above 1 the voice is made slower than it plays.
    pub making_per_sec: f32,
    /// Seconds of sound per character of text.
    pub secs_per_char: f32,
}

/// What a computer is assumed to manage before its first line is timed.
pub const FIRST_PACE: Pace = Pace {
    making_per_sec: 0.7,
    secs_per_char: 0.07,
};
/// How much each new line moves the learned pace.
const PACE_WEIGHT: f32 = 0.3;
/// A rest between two sentences up to this long sounds like taking a breath, not like a fault.
const BREATH_SECS: f32 = 0.6;
/// The most sound made ahead before starting: a reply may rest once more rather than start late.
const LONGEST_WAIT_SECS: f32 = 4.0;

impl Pace {
    /// Learns from one made line of `chars` characters. A line kept from before teaches nothing.
    pub fn learn(&mut self, sound: &Sound, chars: usize) {
        let secs = sound.secs();
        if secs <= 0.0 || chars == 0 || sound.making.is_zero() {
            return;
        }
        let making = sound.making.as_secs_f32() / secs;
        let per_char = secs / chars as f32;
        self.making_per_sec += PACE_WEIGHT * (making - self.making_per_sec);
        self.secs_per_char += PACE_WEIGHT * (per_char - self.secs_per_char);
    }

    /** Whether `ready_secs` of made sound can start playing while lines of
    `waiting` characters, in order, are still to be made: each has to be done
    about when the sound before it ends. */
    pub fn can_start(&self, ready_secs: f32, waiting: impl IntoIterator<Item = usize>) -> bool {
        if ready_secs <= 0.0 {
            return false;
        }
        if ready_secs >= LONGEST_WAIT_SECS {
            return true;
        }
        let (mut plays_until, mut made_at) = (ready_secs, 0.0);
        waiting.into_iter().all(|chars| {
            let secs = chars as f32 * self.secs_per_char;
            made_at += secs * self.making_per_sec;
            let in_time = made_at <= plays_until + BREATH_SECS;
            plays_until += secs;
            in_time
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::sound_for_tests as sound;

    #[test]
    fn a_fast_computer_starts_at_once_and_a_slow_one_waits_just_enough() {
        let fast = Pace {
            making_per_sec: 0.5,
            secs_per_char: 0.07,
        };
        assert!(fast.can_start(1.0, [40, 60, 50]));
        assert!(!fast.can_start(0.0, []), "nothing made, nothing to play");
        assert!(
            !fast.can_start(0.5, [100]),
            "a long line after a short one would leave a hole"
        );
        let slow = Pace {
            making_per_sec: 1.5,
            secs_per_char: 0.1,
        };
        // Lines of 2 seconds are made in 3: the first is a second short, the next a second more.
        assert!(slow.can_start(2.4, [20]));
        assert!(!slow.can_start(2.4, [20, 20]));
        assert!(slow.can_start(3.4, [20, 20]));
        assert!(
            slow.can_start(0.5, []),
            "the last line plays as soon as it is made"
        );
        assert!(
            slow.can_start(LONGEST_WAIT_SECS, [100; 50]),
            "the wait has a limit"
        );
    }

    #[test]
    fn the_pace_learns_from_made_lines() {
        let mut pace = FIRST_PACE;
        let line = sound(24_000 * 2, 24_000, 4000);
        for _ in 0..30 {
            pace.learn(&line, 25);
        }
        assert!((pace.making_per_sec - 2.0).abs() < 0.01);
        assert!((pace.secs_per_char - 0.08).abs() < 0.001);
        let before = pace;
        pace.learn(&sound(0, 24_000, 10), 5);
        pace.learn(&sound(24_000, 24_000, 0), 5);
        assert_eq!(pace, before, "empty and kept lines teach nothing");
    }
}
