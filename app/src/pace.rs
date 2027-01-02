/*!
    How smoothly Dendri's windows move, for the log: after each animation one
    line says how many frames it got, how evenly they came and where the time
    went. It holds times and window names only, so it can be shared as it is.
*/

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use egui::{Id, Ui, ViewportBuilder, ViewportId};

/// A frame this many pictures after the last one counts as late.
const LATE: f32 = 1.5;
/// The display rate assumed where the system does not say.
const USUAL_PERIOD: Duration = Duration::from_micros(16_667);
/// Moves with fewer frames than this say nothing about smoothness.
const FEWEST_FRAMES: usize = 4;

/// What one window took in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Took {
    window: &'static str,
    /// Deciding what to draw.
    laying_out: Duration,
    /// Everything after: handing it to the graphics card and waiting for the display.
    showing: Duration,
}

fn took_id() -> Id {
    Id::unique("dendri-window-times")
}

/** Shows a window beside Dendri's own and notes what it took. Every window
that is drawn together with Dendri goes through here. */
pub fn show_window(
    ctx: &egui::Context,
    id: ViewportId,
    window: &'static str,
    builder: ViewportBuilder,
    mut add_contents: impl FnMut(&mut Ui),
) {
    let started = Instant::now();
    let mut laying_out = Duration::ZERO;
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        // The library lays a frame out twice when a size turns out different.
        let began = Instant::now();
        add_contents(ui);
        laying_out += began.elapsed();
    });
    let took = Took {
        window,
        laying_out,
        showing: started.elapsed().saturating_sub(laying_out),
    };
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Vec<Took>>(took_id())
            .push(took);
    });
}

/// One animation as it plays.
#[derive(Debug)]
struct Run {
    what: &'static str,
    began: Instant,
    /// The processor time this thread had used when it began.
    spent: Option<Duration>,
    last: Instant,
    gaps: Vec<Duration>,
    windows: Vec<(&'static str, Duration, Duration)>,
}

/// Watches every animation and writes its line when it ends.
#[derive(Debug, Default)]
pub struct Watch {
    period: Option<Duration>,
    run: Option<Run>,
}

impl Watch {
    /// `period` is how long the display shows one picture, when that is known.
    pub fn new(period: Option<Duration>) -> Self {
        Self { period, run: None }
    }

    /// A frame is drawn. `what` names the animation that is playing, if one is.
    pub fn frame(&mut self, ctx: &egui::Context, what: Option<&'static str>) {
        let took = ctx.data_mut(|data| data.remove_temp::<Vec<Took>>(took_id()));
        let now = Instant::now();
        if self.run.as_ref().map(|run| run.what) != what {
            if let Some(run) = self.run.take() {
                self.write(&run, now);
            }
            self.run = what.map(|what| Run {
                what,
                began: now,
                spent: dendri_desktop::pacing::thread_time(),
                last: now,
                gaps: Vec::new(),
                windows: Vec::new(),
            });
            return;
        }
        let Some(run) = &mut self.run else {
            return;
        };
        run.gaps.push(now.saturating_duration_since(run.last));
        run.last = now;
        for took in took.unwrap_or_default() {
            match run
                .windows
                .iter_mut()
                .find(|(window, ..)| *window == took.window)
            {
                Some((_, laying_out, showing)) => {
                    *laying_out += took.laying_out;
                    *showing += took.showing;
                }
                None => run
                    .windows
                    .push((took.window, took.laying_out, took.showing)),
            }
        }
    }

    fn write(&self, run: &Run, now: Instant) {
        if run.gaps.len() < FEWEST_FRAMES {
            return;
        }
        let lasted = now.saturating_duration_since(run.began);
        let pace = Pace::of(&run.gaps, self.period.unwrap_or(USUAL_PERIOD));
        let frames = run.gaps.len() as u32;
        let mut windows = String::new();
        for (window, laying_out, showing) in &run.windows {
            let gap = if windows.is_empty() { "" } else { ", " };
            // Writing to a string never fails.
            let _ = write!(
                windows,
                "{gap}{window} {:.1}+{:.1}",
                ms(*laying_out / frames),
                ms(*showing / frames)
            );
        }
        let busy = run
            .spent
            .zip(dendri_desktop::pacing::thread_time())
            .map(|(before, after)| after.saturating_sub(before).as_secs_f32())
            .map(|spent| (spent / lasted.as_secs_f32().max(f32::EPSILON) * 100.0).round());
        tracing::info!(
            what = run.what,
            frames,
            lasted_ms = lasted.as_millis() as u64,
            a_second = pace.a_second.round(),
            usual_ms = tenths(pace.usual),
            worst_ms = tenths(pace.worst),
            late = pace.late,
            display_ms = self.period.map(tenths),
            busy_percent = busy,
            // Milliseconds a frame: laying out + showing.
            windows,
            "animation"
        );
    }
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}

fn tenths(time: Duration) -> f32 {
    (ms(time) * 10.0).round() / 10.0
}

/// How evenly the frames of one animation came.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// Frames a second over all of it.
    pub a_second: f32,
    /// The middle one of the times between frames.
    pub usual: Duration,
    pub worst: Duration,
    /// Frames that came so long after the last that the display showed the same picture again.
    pub late: usize,
}

impl Pace {
    /// From the times between frames, on a display that shows each picture for `period`.
    pub fn of(gaps: &[Duration], period: Duration) -> Self {
        let mut sorted = gaps.to_vec();
        sorted.sort_unstable();
        let total: Duration = sorted.iter().sum();
        Self {
            a_second: sorted.len() as f32 / total.as_secs_f32().max(f32::EPSILON),
            usual: sorted.get(sorted.len() / 2).copied().unwrap_or_default(),
            worst: sorted.last().copied().unwrap_or_default(),
            late: gaps
                .iter()
                .filter(|gap| **gap > period.mul_f32(LATE))
                .count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pace_counts_late_frames_and_finds_the_worst() {
        let period = Duration::from_millis(16);
        let gaps = [16, 16, 17, 33, 16, 15, 50].map(Duration::from_millis);
        let pace = Pace::of(&gaps, period);
        assert_eq!(pace.late, 2);
        assert_eq!(pace.worst, Duration::from_millis(50));
        assert_eq!(pace.usual, Duration::from_millis(16));
        assert!((pace.a_second - 7.0 / 0.163).abs() < 0.1, "{pace:?}");
        assert_eq!(Pace::of(&[], period).late, 0);
    }

    #[test]
    fn each_window_of_an_animation_is_added_up() {
        let ctx = egui::Context::default();
        let mut watch = Watch::new(None);
        let show = |ctx: &egui::Context| {
            show_window(
                ctx,
                ViewportId::from_hash_of("a"),
                "a",
                ViewportBuilder::default(),
                |_| std::thread::sleep(Duration::from_millis(1)),
            );
        };
        for frame in 0..6 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                show(ui.ctx());
                watch.frame(ui.ctx(), (frame < 5).then_some("opening"));
            });
            if frame == 4 {
                let run = watch.run.as_ref().expect("it is playing");
                assert_eq!(run.gaps.len(), 4);
                assert_eq!(run.windows.len(), 1);
                assert!(run.windows[0].1 >= Duration::from_millis(4));
            }
        }
        assert!(watch.run.is_none());
    }
}
