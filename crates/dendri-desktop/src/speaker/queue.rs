/*!
    Lines waiting to be played, in order, each with its sound once it is made.
*/

use std::collections::VecDeque;

use super::Sound;

/// One queued line and its sound once the maker has it.
struct Queued {
    id: u64,
    volume: f64,
    chars: usize,
    /// None while being made; Some(None) when making it failed.
    sound: Option<Option<Sound>>,
}

/// Lines waiting to be played, in order.
#[derive(Default)]
pub struct Queue {
    lines: VecDeque<Queued>,
    next_id: u64,
}

impl Queue {
    /// Adds a line and returns its id, which the maker's answer will carry.
    pub fn push(&mut self, volume: f64, chars: usize) -> u64 {
        self.next_id += 1;
        self.lines.push_back(Queued {
            id: self.next_id,
            volume,
            chars,
            sound: None,
        });
        self.next_id
    }

    /// Stores the maker's sound; answers for dropped lines are ignored.
    pub fn fill(&mut self, id: u64, sound: Option<Sound>) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
            line.sound = Some(sound);
        }
    }

    /// How many characters the line with `id` has, while it is queued.
    pub fn chars(&self, id: u64) -> Option<usize> {
        self.lines
            .iter()
            .find(|line| line.id == id)
            .map(|line| line.chars)
    }

    /** The next line ready to play with its volume, skipping lines that failed.
    None while the front line is still being made. */
    pub fn next_ready(&mut self) -> Option<(Sound, f64)> {
        loop {
            match self.lines.front()?.sound {
                None => return None,
                Some(None) => {
                    self.lines.pop_front();
                }
                Some(Some(_)) => {
                    let line = self.lines.pop_front()?;
                    return line.sound.flatten().map(|sound| (sound, line.volume));
                }
            }
        }
    }

    /// The front line's sample rate once it is made.
    pub fn next_rate(&self) -> Option<u32> {
        self.lines
            .iter()
            .find_map(|line| match &line.sound {
                None => Some(None),
                Some(None) => None,
                Some(Some(sound)) => Some(Some(sound.rate)),
            })
            .flatten()
    }

    /// How many characters each line still being made has, in order.
    pub fn waiting(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines
            .iter()
            .filter(|line| line.sound.is_none())
            .map(|line| line.chars)
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::sound_for_tests as sound;

    #[test]
    fn lines_play_in_order_once_made_and_failed_ones_are_skipped() {
        let mut queue = Queue::default();
        let first = queue.push(1.0, 10);
        let second = queue.push(0.5, 20);
        let third = queue.push(0.8, 30);
        assert_eq!(queue.waiting().collect::<Vec<_>>(), [10, 20, 30]);
        assert_eq!(queue.chars(second), Some(20));
        queue.fill(second, Some(sound(2, 24_000, 1)));
        assert_eq!(
            queue.next_ready(),
            None,
            "the first line is still being made"
        );
        assert_eq!(queue.next_rate(), None);
        queue.fill(first, None);
        assert_eq!(queue.next_rate(), Some(24_000), "a failed line is skipped");
        assert_eq!(queue.next_ready(), Some((sound(2, 24_000, 1), 0.5)));
        assert_eq!(queue.next_ready(), None);
        queue.fill(third, Some(sound(3, 22_050, 1)));
        queue.fill(99, Some(sound(9, 1, 1)));
        assert_eq!(queue.chars(99), None, "dropped lines are ignored");
        assert_eq!(queue.next_ready(), Some((sound(3, 22_050, 1), 0.8)));
        assert!(queue.is_empty());
    }

    #[test]
    fn a_stop_drops_every_waiting_line() {
        let mut queue = Queue::default();
        let line = queue.push(1.0, 5);
        queue.push(1.0, 5);
        queue.clear();
        queue.fill(line, Some(sound(1, 24_000, 1)));
        assert_eq!(queue.chars(line), None);
        assert!(queue.is_empty());
        assert_eq!(queue.next_ready(), None);
    }
}
