/*!
    Notices when what lies under a drawing moves on: its window was moved,
    closed or covered, the page scrolled, or it now shows something else. The
    drawing then points at nothing, so the app takes it off the screen.

    One thread looks a few times a second, only while there is something to
    watch, and only at the part of the screen around each drawing. A video, a
    blinking caret or a button lighting up under the mouse is not a move.
*/

mod motion;
mod window;

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use image::RgbaImage;

use crate::ScreenRect;
use window::Place;

/// Time between looks.
const EVERY: Duration = Duration::from_millis(350);
/// Screen around a drawing that is watched with it, in pixels.
const SURROUNDINGS: i32 = 140;

/// One drawing to watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watched {
    pub id: u64,
    /// What it covers, in screen pixels.
    pub area: ScreenRect,
}

#[derive(Default)]
struct Shared {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

#[derive(Default)]
struct Wanted {
    list: Vec<Watched>,
    stop: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Wanted> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.wanted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Watches until it is dropped.
pub struct UnderlayWatch {
    shared: Arc<Shared>,
}

impl UnderlayWatch {
    /// Starts watching nothing yet. `moved` is called with the id of each drawing left behind.
    pub fn start(moved: Box<dyn Fn(u64) + Send>) -> Self {
        let shared = Arc::<Shared>::default();
        let thread_shared = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("dendri-underlay".into())
            .spawn(move || watch(&thread_shared, &*moved));
        if let Err(error) = spawned {
            tracing::warn!(%error, "drawings will not notice what is under them moving");
        }
        Self { shared }
    }

    /// Replaces what is watched. A drawing whose place changed is looked at afresh.
    pub fn set(&self, list: Vec<Watched>) {
        let mut wanted = self.shared.lock();
        if wanted.list != list {
            wanted.list = list;
            self.shared.changed.notify_one();
        }
    }
}

impl Drop for UnderlayWatch {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_one();
    }
}

/// What was under a drawing when the watch first saw it hold still.
struct Seen {
    watched: Watched,
    place: Option<Place>,
    /// The first still picture, to compare later ones with.
    before: Option<RgbaImage>,
    latest: Option<RgbaImage>,
}

impl Seen {
    fn new(watched: Watched) -> Self {
        Self {
            watched,
            place: Place::under(middle(watched.area)),
            before: None,
            latest: None,
        }
    }

    /// Takes a fresh look and says whether what was there has moved on.
    fn moved_on(&mut self, look: impl Fn(ScreenRect) -> Option<RgbaImage>) -> bool {
        if self
            .place
            .as_ref()
            .is_some_and(|place| place.left(middle(self.watched.area)))
        {
            return true;
        }
        let Some(now) = look(around(self.watched.area)) else {
            return false;
        };
        let still = self
            .latest
            .as_ref()
            .is_some_and(|latest| crate::change::compare(latest, &now).is_still());
        let moved = match &self.before {
            None => {
                if still {
                    self.before = Some(now.clone());
                }
                false
            }
            Some(before) => motion::moved_on(before, &now, still),
        };
        self.latest = Some(now);
        moved
    }
}

fn watch(shared: &Shared, moved: &dyn Fn(u64)) {
    let mut seen: Vec<Seen> = Vec::new();
    loop {
        let wanted = {
            let mut wanted = shared.lock();
            while wanted.list.is_empty() && !wanted.stop {
                seen.clear();
                wanted = shared
                    .changed
                    .wait(wanted)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            if wanted.stop {
                return;
            }
            wanted.list.clone()
        };
        seen.retain(|seen| wanted.contains(&seen.watched));
        for watched in &wanted {
            if !seen.iter().any(|seen| seen.watched == *watched) {
                seen.push(Seen::new(*watched));
            }
        }
        for item in &mut seen {
            if item.moved_on(crate::capture::region) {
                tracing::debug!(id = item.watched.id, "what was under a drawing moved on");
                moved(item.watched.id);
            }
        }
        thread::sleep(EVERY);
    }
}

fn middle(area: ScreenRect) -> (i32, i32) {
    (area.x + area.width / 2, area.y + area.height / 2)
}

fn around(area: ScreenRect) -> ScreenRect {
    ScreenRect {
        x: area.x - SURROUNDINGS,
        y: area.y - SURROUNDINGS,
        width: area.width + SURROUNDINGS * 2,
        height: area.height + SURROUNDINGS * 2,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use motion::tests::page;

    /// Feeds a list of pictures to one drawing's watch and says at which look it let go.
    fn lets_go_at(pictures: Vec<RgbaImage>) -> Option<usize> {
        let mut seen = Seen {
            watched: Watched {
                id: 1,
                area: ScreenRect {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
            },
            place: None,
            before: None,
            latest: None,
        };
        let pictures = RefCell::new(pictures.into_iter());
        let count = pictures.borrow().len();
        (0..count).find(|_| seen.moved_on(|_| pictures.borrow_mut().next()))
    }

    #[test]
    fn a_still_page_keeps_its_drawing() {
        assert_eq!(lets_go_at(vec![page(0); 6]), None);
    }

    #[test]
    fn a_scrolled_page_loses_it_at_once() {
        assert_eq!(
            lets_go_at(vec![page(0), page(0), page(0), page(48)]),
            Some(3)
        );
    }

    #[test]
    fn a_page_still_loading_is_not_a_move() {
        assert_eq!(
            lets_go_at(vec![page(0), page(300), page(900), page(900), page(900)]),
            None
        );
    }

    #[test]
    fn a_screen_that_cannot_be_read_keeps_its_drawing() {
        let mut seen = Seen::new(Watched {
            id: 1,
            area: ScreenRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
        });
        seen.place = None;
        assert!(!seen.moved_on(|_| None));
    }

    #[test]
    fn dropping_the_watch_ends_its_thread() {
        let watch = UnderlayWatch::start(Box::new(|_| {}));
        let shared = Arc::downgrade(&watch.shared);
        drop(watch);
        for _ in 0..100 {
            if shared.upgrade().is_none() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("the thread is still running");
    }
}
