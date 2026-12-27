/*!
    The drawings on the screen, shared by the tools that make them and the
    layer that shows them. One that faded or was erased is remembered for a
    while, so "make it bigger" or "bring the arrow back" still finds it.
*/

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{Drawing, Figure};

/// Most drawings on the screen at once; the oldest make room for new ones.
const MOST_SHOWN: usize = 200;
/// How long after it left a drawing is still mentioned to the model.
const WORTH_TELLING: Duration = Duration::from_secs(600);
/// How many that left the screen are remembered.
const REMEMBERED: usize = 20;

/// A drawing on the screen and how its time stands.
#[derive(Debug, Clone)]
pub struct Shown {
    pub drawing: Arc<Drawing>,
    /// When it was put there, or last brought back or changed.
    pub since: Instant,
    /// When it began to leave, while it fades out.
    pub leaving: Option<Instant>,
}

#[derive(Debug, Clone)]
struct Entry {
    shown: Shown,
    /// It has faded out and is only remembered.
    gone: bool,
}

#[derive(Debug, Default)]
struct State {
    entries: Vec<Entry>,
    next_id: u64,
}

/// The drawings of one Dendri. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct Board {
    state: Arc<Mutex<State>>,
    /// Whether anything shows the board; without a layer, drawing is refused.
    visible: bool,
}

impl Board {
    /// A board for a system that can show drawings over other apps, or one that cannot.
    pub fn new(visible: bool) -> Self {
        Self {
            state: Arc::default(),
            visible,
        }
    }

    pub fn can_show(&self) -> bool {
        self.visible
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /** Puts a drawing up and returns its name. One with the name of a drawing
    the model named itself replaces it; a plain shape name gets a number. */
    pub fn add(&self, mut drawing: Drawing, now: Instant) -> String {
        let mut state = self.state();
        state.next_id += 1;
        drawing.id = state.next_id;
        let own_name = crate::drawing::shapes::find(&drawing.name).is_none() && !drawing.hint;
        if own_name {
            let name = drawing.name.to_lowercase();
            state
                .entries
                .retain(|entry| entry.shown.drawing.name.to_lowercase() != name);
        } else {
            drawing.name = numbered(&state.entries, &drawing.name);
        }
        let name = drawing.name.clone();
        state.entries.push(Entry {
            shown: Shown {
                drawing: Arc::new(drawing),
                since: now,
                leaving: None,
            },
            gone: false,
        });
        let shown = state.entries.iter().filter(|entry| !entry.gone).count();
        let extra = shown.saturating_sub(MOST_SHOWN);
        for entry in state
            .entries
            .iter_mut()
            .filter(|entry| !entry.gone)
            .take(extra)
        {
            entry.shown.leaving.get_or_insert(now);
        }
        name
    }

    /** Changes the drawing called `name` and brings it back when it had left.
    `name` may be part of the name, and "it" or nothing means the newest. The
    error lists the names there are. */
    pub fn change(
        &self,
        name: &str,
        now: Instant,
        change: impl FnOnce(&mut Drawing) -> Result<(), String>,
    ) -> Result<String, String> {
        let mut state = self.state();
        let index = find(&state.entries, name).ok_or_else(|| no_such(&state.entries, name))?;
        let entry = &mut state.entries[index];
        let mut drawing = Drawing::clone(&entry.shown.drawing);
        change(&mut drawing)?;
        let name = drawing.name.clone();
        entry.shown = Shown {
            drawing: Arc::new(drawing),
            since: now,
            leaving: None,
        };
        entry.gone = false;
        Ok(name)
    }

    /// Starts fading out the drawings called `names`, and returns the ones found.
    pub fn erase(&self, names: &[String], now: Instant) -> Result<Vec<String>, String> {
        let mut state = self.state();
        let mut found = Vec::new();
        for name in names {
            let index = find(&state.entries, name).ok_or_else(|| no_such(&state.entries, name))?;
            found.push(index);
        }
        Ok(found
            .into_iter()
            .map(|index| {
                let shown = &mut state.entries[index].shown;
                shown.leaving.get_or_insert(now);
                shown.drawing.name.clone()
            })
            .collect())
    }

    /// Starts fading out everything, and returns how many there were.
    pub fn erase_all(&self, now: Instant) -> usize {
        let mut state = self.state();
        let mut count = 0;
        for entry in state.entries.iter_mut().filter(|entry| !entry.gone) {
            if entry.shown.leaving.is_none() {
                entry.shown.leaving = Some(now);
                count += 1;
            }
        }
        count
    }

    /// Starts fading out the drawing with this id, unless it is kept.
    pub fn let_go(&self, id: u64, now: Instant) {
        let mut state = self.state();
        let entry = state
            .entries
            .iter_mut()
            .find(|entry| entry.shown.drawing.id == id && !entry.gone);
        if let Some(entry) = entry.filter(|entry| !entry.shown.drawing.keep) {
            entry.shown.leaving.get_or_insert(now);
        }
    }

    /// Whether a drawing is on the screen now, fading ones not counted.
    pub fn any_shown(&self) -> bool {
        self.state()
            .entries
            .iter()
            .any(|entry| !entry.gone && entry.shown.leaving.is_none())
    }

    /** What is on the screen at `now`. Drawings whose time is up start to
    leave, unless `hold` keeps them, such as while Dendri still talks about
    them; ones that have finished fading are only remembered. */
    pub fn on_screen(
        &self,
        now: Instant,
        usual: Duration,
        fade: Duration,
        hold: bool,
    ) -> Vec<Shown> {
        let mut state = self.state();
        for entry in state.entries.iter_mut().filter(|entry| !entry.gone) {
            let shown = &mut entry.shown;
            let stays = shown.drawing.seconds.map_or(usual, Duration::from_secs_f32);
            let over = now.saturating_duration_since(shown.since) >= stays;
            if over && !shown.drawing.keep && !hold {
                shown.leaving.get_or_insert(now);
            }
            entry.gone = shown
                .leaving
                .is_some_and(|at| now.saturating_duration_since(at) >= fade);
        }
        let gone = state.entries.iter().filter(|entry| entry.gone).count();
        let mut forget = gone.saturating_sub(REMEMBERED);
        state.entries.retain(|entry| {
            // Boxes around what Dendri is about to use are not worth bringing back.
            if entry.gone && entry.shown.drawing.hint {
                return false;
            }
            let drop = entry.gone && forget > 0;
            forget -= usize::from(drop);
            !drop
        });
        state
            .entries
            .iter()
            .filter(|entry| !entry.gone)
            .map(|entry| entry.shown.clone())
            .collect()
    }

    /** What a request needs to know about the drawings, so "make it bigger" is
    understood without a look at the screen. Nothing when there are none. */
    pub fn note(&self, now: Instant) -> Option<String> {
        let drawn = self.describe(now, |_, _| None);
        (!drawn.is_empty()).then(|| format!("What you drew on the user's screen:\n{drawn}"))
    }

    /** One line for each drawing, for the model: its name, what it is and
    where it is, with `place` turning screen pixels into what the model uses.
    Ones that left a while ago are not worth telling. */
    pub fn describe(&self, now: Instant, place: impl Fn(f32, f32) -> Option<(f32, f32)>) -> String {
        let state = self.state();
        let lines: Vec<String> = state
            .entries
            .iter()
            .filter(|entry| !entry.shown.drawing.hint)
            .filter(|entry| {
                entry
                    .shown
                    .leaving
                    .is_none_or(|at| now.saturating_duration_since(at) < WORTH_TELLING)
            })
            .map(|entry| {
                let drawing = &entry.shown.drawing;
                let [left, top, right, bottom] = drawing.bounds();
                let at = place(left, top)
                    .zip(place(right, bottom))
                    .map(|((left, top), (right, bottom))| {
                        format!(
                            " from ({}, {}) to ({}, {})",
                            left.round(),
                            top.round(),
                            right.round(),
                            bottom.round()
                        )
                    })
                    .unwrap_or_default();
                let words = match &drawing.figure {
                    Figure::Text { text, .. } => format!(" saying \"{text}\""),
                    _ if drawing.label.is_empty() => String::new(),
                    _ => format!(" labeled \"{}\"", drawing.label),
                };
                let state = match (entry.gone || entry.shown.leaving.is_some(), drawing.keep) {
                    (true, _) => ", no longer shown",
                    (false, true) => ", kept",
                    (false, false) => "",
                };
                format!("- {}{words}{at}{state}", drawing.name)
            })
            .collect();
        lines.join("\n")
    }
}

/// `shape`, or `shape 2` and so on when that name is taken.
fn numbered(entries: &[Entry], shape: &str) -> String {
    let taken = |name: &str| {
        entries
            .iter()
            .any(|entry| entry.shown.drawing.name.eq_ignore_ascii_case(name))
    };
    if !taken(shape) {
        return shape.to_owned();
    }
    (2..)
        .map(|number| format!("{shape} {number}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| shape.to_owned())
}

/// Words that mean the newest drawing rather than a name.
const NEWEST: &[&str] = &["", "it", "that", "last", "newest"];

/// The newest drawing with this name, else the newest whose name holds it; shown ones first.
fn find(entries: &[Entry], name: &str) -> Option<usize> {
    let wanted = name.trim().to_lowercase();
    let mut order: Vec<usize> = (0..entries.len())
        .filter(|index| !entries[*index].shown.drawing.hint)
        .collect();
    order.sort_by_key(|index| {
        (
            entries[*index].gone,
            std::cmp::Reverse(entries[*index].shown.drawing.id),
        )
    });
    if NEWEST.contains(&wanted.as_str()) {
        return order.first().copied();
    }
    let named = |index: &usize| entries[*index].shown.drawing.name.to_lowercase();
    order
        .iter()
        .find(|index| named(index) == wanted)
        .or_else(|| order.iter().find(|index| named(index).contains(&wanted)))
        .copied()
}

fn no_such(entries: &[Entry], name: &str) -> String {
    let names: Vec<&str> = entries
        .iter()
        .filter(|entry| !entry.shown.drawing.hint)
        .map(|entry| entry.shown.drawing.name.as_str())
        .collect();
    if names.is_empty() {
        "nothing is drawn on the screen".to_owned()
    } else {
        format!(
            "no drawing is called \"{name}\"; there is {}",
            names.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Line;

    const USUAL: Duration = Duration::from_secs(8);
    const FADE: Duration = Duration::from_millis(500);

    fn line(name: &str) -> Drawing {
        Drawing::new(
            name,
            Figure::Lines(vec![Line {
                points: vec![[0.0, 0.0], [10.0, 20.0]],
                ..Line::default()
            }]),
        )
    }

    fn names(board: &Board, now: Instant) -> Vec<String> {
        board
            .on_screen(now, USUAL, FADE, false)
            .iter()
            .map(|shown| shown.drawing.name.clone())
            .collect()
    }

    #[test]
    fn plain_shapes_are_numbered_and_named_ones_replace_their_namesake() {
        let board = Board::new(true);
        let now = Instant::now();
        assert_eq!(board.add(line("arrow"), now), "arrow");
        assert_eq!(board.add(line("arrow"), now), "arrow 2");
        assert_eq!(board.add(line("Route"), now), "Route");
        assert_eq!(board.add(line("route"), now), "route");
        assert_eq!(names(&board, now), ["arrow", "arrow 2", "route"]);
    }

    #[test]
    fn a_drawing_leaves_when_its_time_is_up_unless_it_is_kept_or_held() {
        let board = Board::new(true);
        let start = Instant::now();
        board.add(line("arrow"), start);
        let mut kept = line("circle");
        kept.keep = true;
        board.add(kept, start);
        let mut quick = line("star");
        quick.seconds = Some(1.0);
        board.add(quick, start);
        let after = start + Duration::from_secs(2);
        assert!(
            board.on_screen(after, USUAL, FADE, true).len() == 3,
            "held while Dendri talks"
        );
        board.on_screen(after, USUAL, FADE, false);
        assert_eq!(names(&board, after + FADE), ["arrow", "circle"]);
        let later = start + Duration::from_secs(60);
        board.on_screen(later, USUAL, FADE, false);
        assert_eq!(names(&board, later + FADE), ["circle"]);
        assert!(board.any_shown());
    }

    #[test]
    fn a_faded_drawing_comes_back_when_it_is_changed() {
        let board = Board::new(true);
        let start = Instant::now();
        board.add(line("arrow"), start);
        board.erase_all(start);
        let later = start + Duration::from_secs(5);
        assert!(names(&board, later).is_empty());
        assert!(!board.any_shown());
        let changed = board.change("it", later, |drawing| {
            drawing.grow(2.0);
            Ok(())
        });
        assert_eq!(changed, Ok("arrow".to_owned()));
        assert_eq!(names(&board, later), ["arrow"]);
    }

    #[test]
    fn a_refused_change_leaves_the_drawing_alone() {
        let board = Board::new(true);
        let now = Instant::now();
        board.add(line("arrow"), now);
        let refused = board.change("arrow", now, |drawing| {
            drawing.grow(9.0);
            Err("no".to_owned())
        });
        assert_eq!(refused, Err("no".to_owned()));
        let shown = board.on_screen(now, USUAL, FADE, false);
        assert_eq!(shown[0].drawing.bounds(), [0.0, 0.0, 10.0, 20.0]);
    }

    #[test]
    fn names_are_found_whole_first_then_in_part_and_the_newest_wins() {
        let board = Board::new(true);
        let now = Instant::now();
        for name in ["arrow", "arrow", "red circle"] {
            board.add(line(name), now);
        }
        let erased = board.erase(&["ARROW".into(), "circle".into()], now);
        assert_eq!(
            erased,
            Ok(vec!["arrow".to_owned(), "red circle".to_owned()])
        );
        let missing = board.erase(&["star".into()], now).expect_err("no star");
        assert!(missing.contains("arrow 2"), "{missing}");
        assert!(Board::new(true).erase(&["it".into()], now).is_err());
    }

    #[test]
    fn moving_what_is_underneath_only_clears_what_is_not_kept() {
        let board = Board::new(true);
        let now = Instant::now();
        board.add(line("arrow"), now);
        let mut kept = line("circle");
        kept.keep = true;
        board.add(kept, now);
        for shown in board.on_screen(now, USUAL, FADE, false) {
            board.let_go(shown.drawing.id, now);
        }
        assert_eq!(names(&board, now + FADE), ["circle"]);
    }

    #[test]
    fn only_so_many_are_shown_and_remembered() {
        let board = Board::new(true);
        let now = Instant::now();
        for _ in 0..MOST_SHOWN + 5 {
            board.add(line("line"), now);
        }
        assert_eq!(names(&board, now + FADE).len(), MOST_SHOWN);
        board.erase_all(now + FADE);
        let later = now + FADE + FADE;
        assert!(names(&board, later).is_empty());
        assert_eq!(board.state().entries.len(), REMEMBERED);
    }

    #[test]
    fn the_model_hears_what_is_drawn_and_where() {
        let board = Board::new(true);
        let now = Instant::now();
        let mut arrow = line("arrow");
        arrow.label = "Save".into();
        board.add(arrow, now);
        let mut hint = line("box");
        hint.hint = true;
        board.add(hint, now);
        let text = board.describe(now, |x, y| Some((x / 2.0, y / 2.0)));
        assert_eq!(text, "- arrow labeled \"Save\" from (0, 0) to (5, 10)");
        board.erase_all(now);
        assert!(board
            .note(now)
            .is_some_and(|note| note.ends_with("no longer shown")));
        assert_eq!(board.note(now + WORTH_TELLING), None);
    }
}
