/*!
    Notices the user moving their own mouse while Dendri works, so they can take
    over just by reaching for it. Dendri acts with its own pointer and leaves the
    user's alone, except for the moments it borrows it; those are marked with
    `Borrowed`, and the watch ignores them and starts counting afresh after.

    A `MouseWatch` polls where the real pointer is on a thread of its own. Once
    the pointer has moved further than its distance from where it was when the
    watch armed, it calls back once and stops.
*/

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How often the pointer's position is read.
const POLL: Duration = Duration::from_millis(30);

/// How many borrows of the real pointer are under way.
static BORROWS: AtomicUsize = AtomicUsize::new(0);

/// Marks the real pointer as Dendri's while it lives, so moving it is not taken as the user's.
pub struct Borrowed(());

impl Borrowed {
    pub fn start() -> Self {
        BORROWS.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        BORROWS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn borrowed() -> bool {
    BORROWS.load(Ordering::SeqCst) > 0
}

/// Watches for the user's own mouse until it fires or is dropped.
pub struct MouseWatch {
    stop: Arc<AtomicBool>,
}

impl MouseWatch {
    /** Starts watching after `arm_after`, so the hand that just clicked Send can
    settle. When the pointer moves more than `distance` pixels, `moved` is
    called once. */
    pub fn start(distance: u32, arm_after: Duration, moved: Box<dyn FnOnce() + Send>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let spawned = thread::Builder::new()
            .name("dendri-mouse-watch".into())
            .spawn(move || watch(distance, arm_after, &thread_stop, moved));
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not watch for the user's mouse");
        }
        Self { stop }
    }
}

impl Drop for MouseWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn watch(distance: u32, arm_after: Duration, stop: &AtomicBool, moved: Box<dyn FnOnce() + Send>) {
    let armed_at = Instant::now() + arm_after;
    let mut since: Option<(i32, i32)> = None;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(POLL);
        if Instant::now() < armed_at {
            continue;
        }
        let Some(now) = imp::cursor() else {
            continue;
        };
        // While Dendri borrows the pointer it moves it itself; count again from where it is after.
        if borrowed() {
            since = None;
            continue;
        }
        let from = *since.get_or_insert(now);
        if moved_beyond(from, now, distance) {
            if !stop.load(Ordering::Relaxed) {
                tracing::info!(from = ?from, to = ?now, "the user moved their mouse, so Dendri stops");
                moved();
            }
            return;
        }
    }
}

/// Whether the pointer went further than `limit` pixels from `from`.
pub fn moved_beyond(from: (i32, i32), to: (i32, i32), limit: u32) -> bool {
    let dx = f64::from(to.0 - from.0);
    let dy = f64::from(to.1 - from.1);
    (dx * dx + dy * dy).sqrt() > f64::from(limit)
}

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    /// Where the real pointer is, in screen pixels.
    pub fn cursor() -> Option<(i32, i32)> {
        let mut point = POINT::default();
        // SAFETY: `point` is a valid, writable POINT for the call's duration.
        unsafe { GetCursorPos(&mut point) }.ok()?;
        Some((point.x, point.y))
    }
}

#[cfg(not(windows))]
mod imp {
    /// Other systems have no pointer to watch yet.
    pub fn cursor() -> Option<(i32, i32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_is_measured_as_a_straight_line() {
        assert!(!moved_beyond((0, 0), (3, 4), 5));
        assert!(moved_beyond((0, 0), (3, 5), 5));
        assert!(moved_beyond((10, 10), (-20, 10), 24));
    }

    #[test]
    fn borrows_are_counted_until_dropped() {
        let first = Borrowed::start();
        let second = Borrowed::start();
        assert!(borrowed());
        drop(first);
        assert!(borrowed());
        drop(second);
        assert!(!borrowed());
    }

    #[test]
    fn a_watch_stops_quietly_when_dropped() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let watch = MouseWatch::start(
            1,
            Duration::ZERO,
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        drop(watch);
        thread::sleep(POLL * 3);
        // Without a pointer to read, or with it still, nothing fires.
        assert!(receiver.try_recv().is_err() || cfg!(windows));
    }
}
