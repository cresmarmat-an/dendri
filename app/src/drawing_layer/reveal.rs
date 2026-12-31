/*!
    How drawings appear: one after another, each stroke following the small
    Dendri's hand, quicker when there are many. Knows only times and lengths;
    the layer draws what it says.
*/

use std::time::Instant;

use dendri_agent::drawing::{Author, Drawing, Figure, Shown};

/// Points a stroke covers in a second.
const PEN_SPEED: f32 = 1_500.0;
/// Shortest and longest time one drawing takes to appear, in seconds.
const STROKE_SECONDS: (f32, f32) = (0.18, 1.1);
/// Seconds a letter takes to be written.
const LETTER_SECONDS: f32 = 0.022;
/// Seconds a picture takes to be put down.
const PICTURE_SECONDS: f32 = 0.3;
/// Seconds the pen takes from one drawing to the next.
const HOP_SECONDS: f32 = 0.12;
/// Drawings put up together are all there within about this many seconds.
const BATCH_SECONDS: f32 = 3.0;
/// A drawing that comes within this many seconds of the last goes on from there.
const STILL_THERE_SECONDS: f32 = 1.0;
/// Longest wait for the small Dendri to walk to where it starts, in seconds.
const LONGEST_WALK: f32 = 1.2;

/// What the hand does while something is drawn, in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pen {
    /// Walk here on its own feet, to start drawing.
    Walk([f32; 2]),
    /// Be exactly here now, between two drawings.
    Lift([f32; 2]),
    /// Be exactly here now, drawing.
    Draw([f32; 2]),
}

impl Pen {
    pub fn at(self) -> [f32; 2] {
        match self {
            Self::Walk(at) | Self::Lift(at) | Self::Draw(at) => at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Waiting,
    /// The small Dendri walks to the start.
    Coming(Instant),
    /// The pen lifts over from the drawing before it.
    Hopping {
        since: Instant,
        from: [f32; 2],
    },
    Drawing(Instant),
    Done,
}

#[derive(Debug, Clone, Copy)]
struct Track {
    id: u64,
    stage: Stage,
    seconds: f32,
    /// How much faster than usual the batch it came with is drawn.
    hurry: f32,
}

/// How drawings appear now.
#[derive(Debug, Clone, Copy)]
pub struct Manner {
    /// Everything is simply there, for people who turned motion down.
    pub instant: bool,
    /// A small Dendri draws, so strokes wait for it to get there.
    pub hand: bool,
    /// The small Dendri stands where it was last sent.
    pub hand_arrived: bool,
}

#[derive(Debug, Default)]
pub struct Reveal {
    tracks: Vec<Track>,
    /// Where and when the last drawing was finished.
    lifted: Option<([f32; 2], Instant)>,
}

impl Reveal {
    /** How much of each drawing shows, 0 to 1 in the order given, and where
    the pen is while something is still being drawn. */
    pub fn step(
        &mut self,
        shown: &[Shown],
        manner: Manner,
        now: Instant,
    ) -> (Vec<f32>, Option<Pen>) {
        self.keep_up(shown, manner.instant);
        self.advance(shown, manner, now);
        let progress: Vec<f32> = shown
            .iter()
            .map(|shown| self.progress(shown.drawing.id, now))
            .collect();
        let pen = shown.iter().zip(&progress).find_map(|(shown, progress)| {
            let track = self.track(shown.drawing.id)?;
            match track.stage {
                Stage::Coming(_) => Some(Pen::Walk(shown.drawing.start())),
                Stage::Hopping { since, from } => {
                    let to = shown.drawing.start();
                    let share = share(since, HOP_SECONDS / track.hurry, now);
                    Some(Pen::Lift(between(from, to, share)))
                }
                Stage::Drawing(_) => Some(Pen::Draw(tip(&shown.drawing, *progress))),
                Stage::Waiting | Stage::Done => None,
            }
        });
        (progress, pen)
    }

    fn track(&self, id: u64) -> Option<Track> {
        self.tracks.iter().find(|track| track.id == id).copied()
    }

    fn progress(&self, id: u64, now: Instant) -> f32 {
        self.track(id).map_or(1.0, |track| match track.stage {
            Stage::Done => 1.0,
            Stage::Drawing(since) => share(since, track.seconds, now),
            Stage::Waiting | Stage::Coming(_) | Stage::Hopping { .. } => 0.0,
        })
    }

    /// Forgets drawings that are gone and lines up new ones.
    fn keep_up(&mut self, shown: &[Shown], instant: bool) {
        self.tracks
            .retain(|track| shown.iter().any(|shown| shown.drawing.id == track.id));
        // What the user drew is there already, stroke by stroke.
        let (users, new): (Vec<&Shown>, Vec<&Shown>) = shown
            .iter()
            .filter(|shown| self.tracks.iter().all(|track| track.id != shown.drawing.id))
            .partition(|shown| shown.drawing.by == Author::User);
        self.tracks.extend(users.into_iter().map(|shown| Track {
            id: shown.drawing.id,
            stage: Stage::Done,
            seconds: 0.0,
            hurry: 1.0,
        }));
        let new: Vec<(u64, f32)> = new
            .into_iter()
            .map(|shown| (shown.drawing.id, seconds_for(&shown.drawing)))
            .collect();
        let total: f32 = new.iter().map(|(_, seconds)| seconds + HOP_SECONDS).sum();
        let hurry = (total / BATCH_SECONDS).max(1.0);
        self.tracks
            .extend(new.into_iter().map(|(id, seconds)| Track {
                id,
                stage: if instant { Stage::Done } else { Stage::Waiting },
                seconds: seconds / hurry,
                hurry,
            }));
    }

    /// Moves the drawing under way on, and starts the next one when it is done.
    fn advance(&mut self, shown: &[Shown], manner: Manner, now: Instant) {
        // Several may finish between two frames, so go on until one is still busy.
        loop {
            let next = shown.iter().find_map(|shown| {
                self.tracks
                    .iter()
                    .position(|track| track.id == shown.drawing.id && track.stage != Stage::Done)
            });
            let Some(index) = next else {
                return;
            };
            let just_lifted = self.lifted.filter(|(_, at)| {
                now.saturating_duration_since(*at).as_secs_f32() < STILL_THERE_SECONDS
            });
            let track = &mut self.tracks[index];
            let over = |since: Instant, seconds: f32| {
                now.saturating_duration_since(since).as_secs_f32() >= seconds
            };
            match track.stage {
                Stage::Waiting => {
                    track.stage = match (manner.hand, just_lifted) {
                        (false, _) => Stage::Drawing(now),
                        (true, Some((from, _))) => Stage::Hopping { since: now, from },
                        (true, None) => Stage::Coming(now),
                    };
                }
                Stage::Coming(since) => {
                    if !manner.hand_arrived && !over(since, LONGEST_WALK) {
                        return;
                    }
                    track.stage = Stage::Drawing(now);
                }
                Stage::Hopping { since, .. } => {
                    if !over(since, HOP_SECONDS / track.hurry) {
                        return;
                    }
                    track.stage = Stage::Drawing(now);
                }
                Stage::Drawing(since) => {
                    if !over(since, track.seconds) {
                        return;
                    }
                    track.stage = Stage::Done;
                    let done = shown
                        .iter()
                        .find(|shown| shown.drawing.id == track.id)
                        .map(|shown| tip(&shown.drawing, 1.0));
                    self.lifted = done.map(|at| (at, now));
                }
                Stage::Done => return,
            }
        }
    }
}

/// How far a stretch of `seconds` that began at `since` is, 0 to 1.
fn share(since: Instant, seconds: f32, now: Instant) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    (now.saturating_duration_since(since).as_secs_f32() / seconds).clamp(0.0, 1.0)
}

fn between(from: [f32; 2], to: [f32; 2], share: f32) -> [f32; 2] {
    [
        from[0] + (to[0] - from[0]) * share,
        from[1] + (to[1] - from[1]) * share,
    ]
}

fn length(points: &[[f32; 2]]) -> f32 {
    points
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
        .sum()
}

/// The points of each line in the order they are drawn, a closed one ending where it began.
pub fn strokes(drawing: &Drawing) -> Vec<Vec<[f32; 2]>> {
    let Figure::Lines(lines) = &drawing.figure else {
        return Vec::new();
    };
    lines
        .iter()
        .map(|line| {
            let mut points = line.points.clone();
            if line.closed {
                points.extend(line.points.first().copied());
            }
            points
        })
        .collect()
}

/// The strokes up to `progress` of their whole length.
pub fn drawn_part(strokes: &[Vec<[f32; 2]>], progress: f32) -> Vec<Vec<[f32; 2]>> {
    if progress >= 1.0 {
        return strokes.to_vec();
    }
    let total: f32 = strokes.iter().map(|points| length(points)).sum();
    let mut left = total * progress.max(0.0);
    let mut part = Vec::new();
    for points in strokes {
        if left <= 0.0 {
            break;
        }
        let mut kept: Vec<[f32; 2]> = points.first().copied().into_iter().collect();
        for pair in points.windows(2) {
            let step = length(pair);
            if step >= left {
                let share = if step > 0.0 { left / step } else { 1.0 };
                kept.push(between(pair[0], pair[1], share));
                left = 0.0;
                break;
            }
            left -= step;
            kept.push(pair[1]);
        }
        part.push(kept);
    }
    part
}

fn seconds_for(drawing: &Drawing) -> f32 {
    let seconds = match &drawing.figure {
        Figure::Lines(_) => {
            let pixels: f32 = strokes(drawing).iter().map(|points| length(points)).sum();
            pixels / drawing.scale.max(0.5) / PEN_SPEED
        }
        Figure::Text { text, .. } => text.chars().count() as f32 * LETTER_SECONDS,
        Figure::Picture { .. } => PICTURE_SECONDS,
    };
    seconds.clamp(STROKE_SECONDS.0, STROKE_SECONDS.1)
}

/// Where the pen is when `progress` of the drawing is there.
fn tip(drawing: &Drawing, progress: f32) -> [f32; 2] {
    let [left, top, right, bottom] = drawing.bounds();
    match &drawing.figure {
        Figure::Lines(_) => drawn_part(&strokes(drawing), progress)
            .last()
            .and_then(|points| points.last().copied())
            .unwrap_or_else(|| drawing.start()),
        Figure::Text { .. } => [left + (right - left) * progress, bottom],
        Figure::Picture { .. } => between([left, top], [right, bottom], progress),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use dendri_agent::drawing::Line;

    use super::*;

    const HAND: Manner = Manner {
        instant: false,
        hand: true,
        hand_arrived: true,
    };

    fn line(id: u64, from: [f32; 2], to: [f32; 2]) -> Shown {
        let mut drawing = Drawing::new(
            "line",
            Figure::Lines(vec![Line {
                points: vec![from, to],
                ..Line::default()
            }]),
        );
        drawing.id = id;
        Shown {
            drawing: Arc::new(drawing),
            since: Instant::now(),
            leaving: None,
        }
    }

    fn after(start: Instant, seconds: f32) -> Instant {
        start + Duration::from_secs_f32(seconds)
    }

    #[test]
    fn a_stroke_waits_for_the_hand_then_follows_it() {
        let mut reveal = Reveal::default();
        let shown = [line(1, [0.0, 0.0], [750.0, 0.0])];
        let start = Instant::now();
        let far = Manner {
            hand_arrived: false,
            ..HAND
        };
        let (progress, pen) = reveal.step(&shown, far, start);
        assert_eq!((progress, pen), (vec![0.0], Some(Pen::Walk([0.0, 0.0]))));
        reveal.step(&shown, HAND, after(start, 0.4));
        let (progress, pen) = reveal.step(&shown, HAND, after(start, 0.65));
        assert!((progress[0] - 0.5).abs() < 0.01, "{progress:?}");
        assert!(matches!(pen, Some(Pen::Draw([x, _])) if (x - 375.0).abs() < 8.0));
        let (progress, pen) = reveal.step(&shown, HAND, after(start, 0.95));
        assert_eq!((progress, pen), (vec![1.0], None));
    }

    #[test]
    fn a_hand_that_never_arrives_holds_nothing_up_for_long() {
        let mut reveal = Reveal::default();
        let shown = [line(1, [0.0, 0.0], [10.0, 0.0])];
        let start = Instant::now();
        let lost = Manner {
            hand_arrived: false,
            ..HAND
        };
        reveal.step(&shown, lost, start);
        reveal.step(&shown, lost, after(start, LONGEST_WALK + 0.01));
        let (progress, _) = reveal.step(&shown, lost, after(start, LONGEST_WALK + 0.5));
        assert_eq!(progress, [1.0]);
    }

    #[test]
    fn many_drawings_are_done_in_about_the_time_of_a_few() {
        let mut reveal = Reveal::default();
        let shown: Vec<Shown> = (0..60)
            .map(|id| line(id, [0.0, 0.0], [900.0, 0.0]))
            .collect();
        let start = Instant::now();
        let mut done_at = None;
        for frame in 0..600 {
            let now = after(start, frame as f32 / 60.0);
            let (progress, _) = reveal.step(&shown, HAND, now);
            if progress.iter().all(|share| *share >= 1.0) {
                done_at = Some(frame as f32 / 60.0);
                break;
            }
        }
        assert!(done_at.is_some_and(|seconds| seconds < 5.0), "{done_at:?}");
    }

    #[test]
    fn with_motion_turned_down_everything_is_there_at_once() {
        let mut reveal = Reveal::default();
        let shown = [line(1, [0.0, 0.0], [900.0, 0.0])];
        let instant = Manner {
            instant: true,
            ..HAND
        };
        assert_eq!(
            reveal.step(&shown, instant, Instant::now()),
            (vec![1.0], None)
        );
    }

    #[test]
    fn a_changed_drawing_is_not_drawn_again_but_one_brought_back_is() {
        let mut reveal = Reveal::default();
        let start = Instant::now();
        let first = [line(1, [0.0, 0.0], [10.0, 0.0])];
        for step in 0..4 {
            reveal.step(&first, HAND, after(start, step as f32));
        }
        let moved = [line(1, [50.0, 0.0], [90.0, 0.0])];
        assert_eq!(reveal.step(&moved, HAND, after(start, 5.0)).0, [1.0]);
        reveal.step(&[], HAND, after(start, 6.0));
        assert_eq!(reveal.step(&moved, HAND, after(start, 7.0)).0, [0.0]);
    }

    #[test]
    fn part_of_the_strokes_is_cut_by_length() {
        let strokes = vec![
            vec![[0.0, 0.0], [10.0, 0.0]],
            vec![[0.0, 5.0], [10.0, 5.0], [10.0, 15.0]],
        ];
        assert!(drawn_part(&strokes, 0.0).is_empty());
        let half = drawn_part(&strokes, 0.5);
        assert_eq!(half, [strokes[0].clone(), vec![[0.0, 5.0], [5.0, 5.0]]]);
        assert_eq!(drawn_part(&strokes, 1.0), strokes);
    }
}
