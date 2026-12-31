/*!
    The user draws on the screen to show Dendri something: a circle around a
    number, an arrow to a button. While drawing is on, the drawing layer catches
    the pointer and `surface` turns its pulls into drawings on the same board
    Dendri draws on, `strip` shows the tools beside the prompt bar, and `tools`
    lists what there is to draw with.

    Drawing is on only while the prompt bar is open and Dendri is not working,
    so the pointer always comes back to the user's apps.
*/

#[cfg(all(test, windows))]
mod live_check;
mod strip;
mod surface;
pub mod tools;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use dendri_agent::drawing::{by_hand, Area, Board, Drawing, Ink, Spot};
use dendri_core::SettingsSection;
use serde::{Deserialize, Serialize};

use tools::{Act, Tool, MARKER_STRENGTH, MARKER_WIDER, TOOLS, WIDTHS};

pub use strip::{height as strip_height, show as show_strip, StripView};
pub use surface::{guides, take_pointer};

/// Points the eraser reaches around a line.
const REACH: f32 = 10.0;
/// Pull of the pointer up to which it was a click, in points.
const CLICK: f32 = 4.0;
/// Screen pixels between two spots of a freehand line; closer ones only add shake.
const SPACING: f32 = 3.0;

/// The tool, color and thickness used last, kept for next time.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SketchSettings {
    pub tool: String,
    pub color: String,
    /// Which of `tools::WIDTHS`.
    pub width: usize,
}

impl SettingsSection for SketchSettings {
    const KEY: &'static str = "sketch";
}

/// Something the user did that they can take back.
#[derive(Debug, Clone, PartialEq)]
enum Did {
    Drew(u64),
    Erased(Vec<u64>),
}

/// The pointer held down, in screen pixels.
#[derive(Debug, Clone, PartialEq)]
struct Pull {
    spots: Vec<Spot>,
    /// Screen pixels per point where it is.
    scale: f32,
}

impl Pull {
    fn first(&self) -> Spot {
        self.spots.first().copied().unwrap_or_default()
    }

    fn last(&self) -> Spot {
        self.spots.last().copied().unwrap_or_default()
    }

    /// The box from where it began to where it is.
    fn area(&self) -> Area {
        let ([x, y], [to_x, to_y]) = (self.first(), self.last());
        [x.min(to_x), y.min(to_y), x.max(to_x), y.max(to_y)]
    }

    fn is_click(&self) -> bool {
        let [left, top, right, bottom] = self.area();
        (right - left).hypot(bottom - top) < CLICK * self.scale
    }
}

#[derive(Debug, Default)]
struct State {
    on: bool,
    /// Counts the times drawing was turned on, so the tools arrive afresh each time.
    session: u64,
    settings: SketchSettings,
    pull: Option<Pull>,
    /// Drawings picked with the eraser.
    picked: Vec<u64>,
    done: Vec<Did>,
    /// Goes up with every change, so each display's window knows to paint again.
    version: u64,
}

/// The user's drawing, shared by the prompt bar and the windows it happens on. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct Sketch {
    state: Arc<Mutex<State>>,
}

impl Sketch {
    pub fn new(settings: SketchSettings) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                settings,
                ..State::default()
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves plain data behind, still safe to use.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn change<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.state();
        state.version += 1;
        change(&mut state)
    }

    pub fn is_on(&self) -> bool {
        self.state().on
    }

    pub fn version(&self) -> u64 {
        self.state().version
    }

    pub fn session(&self) -> u64 {
        self.state().session
    }

    pub fn settings(&self) -> SketchSettings {
        self.state().settings.clone()
    }

    pub fn start(&self) {
        self.change(|state| {
            state.on = true;
            state.session += 1;
            state.done.clear();
            // Drawing is what the button promises; the eraser is one click away.
            if tools::tool(&state.settings.tool).act == Act::Erase {
                state.settings.tool = TOOLS[0].id.to_owned();
            }
        });
    }

    /// Lets go of the pointer. What was drawn stays.
    pub fn end(&self) {
        self.change(|state| {
            state.on = false;
            state.pull = None;
            state.picked.clear();
        });
    }

    pub fn tool(&self) -> &'static Tool {
        tools::tool(&self.state().settings.tool)
    }

    pub fn choose(&self, tool: &Tool) {
        self.change(|state| {
            state.settings.tool = tool.id.to_owned();
            state.pull = None;
            state.picked.clear();
        });
    }

    /// Picks a color to draw in, which also puts the eraser down.
    pub fn choose_color(&self, name: &str) {
        self.change(|state| {
            state.settings.color = name.to_owned();
            state.draw_again();
        });
    }

    /// The thickness chosen, in points.
    pub fn width(&self) -> f32 {
        self.state().width()
    }

    pub fn next_width(&self) {
        self.change(|state| {
            state.settings.width = (state.settings.width + 1) % WIDTHS.len();
            state.draw_again();
        });
    }

    /// Drawings picked to be deleted.
    pub fn picked(&self) -> Vec<u64> {
        self.state().picked.clone()
    }

    /// Whether the pointer is held down on a display.
    fn is_held(&self) -> bool {
        self.state().pull.is_some()
    }

    pub fn press(&self, at: Spot, scale: f32) {
        self.change(|state| {
            state.pull = Some(Pull {
                spots: vec![at],
                scale,
            });
        });
    }

    /// Follows the held pointer, and says whether it is held.
    pub fn pull(&self, to: Spot) -> bool {
        let mut state = self.state();
        let Some(pull) = &mut state.pull else {
            return false;
        };
        let last = pull.last();
        if (to[0] - last[0]).hypot(to[1] - last[1]) >= SPACING {
            pull.spots.push(to);
            state.version += 1;
        }
        true
    }

    /** The pointer is let go: a pull with a shape draws it, one with the eraser
    picks what the box touches. A click with the eraser picks one drawing or
    puts it back, and a second click right after deletes it. */
    pub fn let_go(&self, board: &Board, twice: bool, now: Instant) {
        self.change(|state| {
            let Some(pull) = state.pull.take() else {
                return;
            };
            if tools::tool(&state.settings.tool).act != Act::Erase {
                if let Some(drawing) = state.drawn(&pull) {
                    let id = board.draw(drawing, now);
                    state.done.push(Did::Drew(id));
                }
                return;
            }
            if !pull.is_click() {
                for id in board.pick_in(pull.area()) {
                    if !state.picked.contains(&id) {
                        state.picked.push(id);
                    }
                }
                return;
            }
            let Some(id) = board.pick_at(pull.first(), REACH * pull.scale) else {
                state.picked.clear();
                return;
            };
            let was_picked = state.picked.contains(&id);
            state.picked.retain(|picked| *picked != id);
            if twice {
                state.erase(board, &[id], now);
            } else if !was_picked {
                state.picked.push(id);
            }
        });
    }

    /// The drawing under the pointer as far as it goes, or nothing while nothing is drawn.
    fn under_way(&self) -> Option<Drawing> {
        let state = self.state();
        state.drawn(state.pull.as_ref()?)
    }

    /// The box pulled with the eraser, once it is more than a click.
    fn picking(&self) -> Option<Area> {
        let state = self.state();
        let erases = tools::tool(&state.settings.tool).act == Act::Erase;
        state
            .pull
            .as_ref()
            .filter(|pull| erases && !pull.is_click())
            .map(Pull::area)
    }

    /// Deletes what is picked, or everything on the screen when nothing is.
    pub fn delete(&self, board: &Board, now: Instant) {
        self.change(|state| {
            let picked = std::mem::take(&mut state.picked);
            let ids = if picked.is_empty() {
                board.shown_ids()
            } else {
                picked
            };
            state.erase(board, &ids, now);
        });
    }

    /// Whether there is anything to take back.
    pub fn can_undo(&self) -> bool {
        !self.state().done.is_empty()
    }

    /// Takes back the last drawing or deletion that still can be.
    pub fn undo(&self, board: &Board, now: Instant) {
        self.change(|state| {
            state.picked.clear();
            while let Some(did) = state.done.pop() {
                let undone = match did {
                    Did::Drew(id) => !board.erase_picked(&[id], now).is_empty(),
                    Did::Erased(ids) => board.restore(&ids, now),
                };
                if undone {
                    return;
                }
            }
        });
    }

    /// Forgets picks that have left the screen by another way, such as the clear shortcut.
    pub fn keep_up(&self, board: &Board) {
        let picked = self.picked();
        if picked.is_empty() {
            return;
        }
        let left = board.still_shown(&picked);
        if left.len() != picked.len() {
            self.change(|state| state.picked.retain(|id| left.contains(id)));
        }
    }
}

impl State {
    fn width(&self) -> f32 {
        WIDTHS[self.settings.width.min(WIDTHS.len() - 1)]
    }

    /// Puts the eraser down for the first tool that draws.
    fn draw_again(&mut self) {
        if tools::tool(&self.settings.tool).act == Act::Erase {
            self.settings.tool = TOOLS[0].id.to_owned();
            self.picked.clear();
        }
    }

    /// What `pull` draws with the chosen tool.
    fn drawn(&self, pull: &Pull) -> Option<Drawing> {
        let tool = tools::tool(&self.settings.tool);
        let color = tools::ink(&self.settings.color);
        let ink = if tool.act == Act::Mark {
            Ink {
                color: color.faded(MARKER_STRENGTH),
                thickness: self.width() * MARKER_WIDER,
            }
        } else {
            Ink {
                color,
                thickness: self.width(),
            }
        };
        by_hand(tool.id, tool.shape()?, &pull.spots, ink, pull.scale)
    }

    fn erase(&mut self, board: &Board, ids: &[u64], now: Instant) {
        let left = board.erase_picked(ids, now);
        if !left.is_empty() {
            self.done.push(Did::Erased(left));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sketch(tool: &str) -> (Sketch, Board) {
        let sketch = Sketch::new(SketchSettings::default());
        sketch.start();
        sketch.choose(tools::tool(tool));
        (sketch, Board::new(true))
    }

    fn pull(sketch: &Sketch, board: &Board, spots: &[Spot]) {
        sketch.press(spots[0], 1.0);
        for spot in spots {
            sketch.pull(*spot);
        }
        sketch.let_go(board, false, Instant::now());
    }

    fn click(sketch: &Sketch, board: &Board, at: Spot, twice: bool) {
        sketch.press(at, 1.0);
        sketch.let_go(board, twice, Instant::now());
    }

    fn circles(sketch: &Sketch, board: &Board) -> Vec<u64> {
        for x in [0.0, 200.0, 400.0] {
            pull(sketch, board, &[[x, 0.0], [x + 100.0, 100.0]]);
        }
        board.shown_ids()
    }

    #[test]
    fn a_pull_draws_the_chosen_shape_and_undo_takes_it_back() {
        let (sketch, board) = sketch("circle");
        pull(
            &sketch,
            &board,
            &[[10.0, 10.0], [50.0, 40.0], [110.0, 60.0]],
        );
        let marks = board.users_marks();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].name, "circle");
        assert!(sketch.can_undo());
        sketch.undo(&board, Instant::now());
        assert!(!board.any_shown() && !sketch.can_undo());
    }

    #[test]
    fn a_click_with_a_shape_draws_nothing() {
        let (sketch, board) = sketch("box");
        click(&sketch, &board, [10.0, 10.0], false);
        assert!(!board.any_shown() && !sketch.can_undo());
    }

    #[test]
    fn a_marker_is_wide_and_see_through() {
        let (sketch, board) = sketch("marker");
        pull(&sketch, &board, &[[0.0, 0.0], [60.0, 0.0], [120.0, 0.0]]);
        let marks = board.users_marks();
        let style = &marks[0].style;
        assert!(style.color.is_some_and(|color| color.a < u8::MAX));
        assert_eq!(style.thickness, Some(WIDTHS[0] * MARKER_WIDER));
    }

    #[test]
    fn the_eraser_picks_several_and_deletes_only_those() {
        let (sketch, board) = sketch("circle");
        let ids = circles(&sketch, &board);
        sketch.choose(tools::tool("eraser"));
        pull(&sketch, &board, &[[-20.0, -20.0], [250.0, 120.0]]);
        assert_eq!(sketch.picked(), &ids[..2]);
        // A click puts one back, and another click picks the third as well.
        click(&sketch, &board, [50.0, 50.0], false);
        click(&sketch, &board, [450.0, 50.0], false);
        assert_eq!(sketch.picked(), &ids[1..]);
        sketch.delete(&board, Instant::now());
        assert_eq!(board.shown_ids(), &ids[..1]);
        assert!(sketch.picked().is_empty());
        sketch.undo(&board, Instant::now());
        assert_eq!(board.shown_ids(), ids);
    }

    #[test]
    fn a_double_click_deletes_one_and_a_click_beside_everything_lets_go() {
        let (sketch, board) = sketch("circle");
        let ids = circles(&sketch, &board);
        sketch.choose(tools::tool("eraser"));
        click(&sketch, &board, [50.0, 50.0], false);
        click(&sketch, &board, [50.0, 50.0], true);
        assert_eq!(board.shown_ids(), &ids[1..]);
        click(&sketch, &board, [250.0, 50.0], false);
        assert_eq!(sketch.picked().len(), 1);
        click(&sketch, &board, [900.0, 900.0], false);
        assert!(sketch.picked().is_empty());
        assert_eq!(board.shown_ids().len(), 2);
    }

    #[test]
    fn deleting_with_nothing_picked_clears_all_and_can_be_undone() {
        let (sketch, board) = sketch("circle");
        let ids = circles(&sketch, &board);
        sketch.delete(&board, Instant::now());
        assert!(!board.any_shown());
        sketch.undo(&board, Instant::now());
        assert_eq!(board.shown_ids(), ids);
    }

    #[test]
    fn undo_skips_what_was_cleared_another_way() {
        let (sketch, board) = sketch("circle");
        circles(&sketch, &board);
        let now = Instant::now();
        board.erase_all(now);
        sketch.undo(&board, now);
        assert!(!board.any_shown() && !sketch.can_undo());
    }

    #[test]
    fn picks_that_left_are_forgotten() {
        let (sketch, board) = sketch("circle");
        circles(&sketch, &board);
        sketch.choose(tools::tool("eraser"));
        pull(&sketch, &board, &[[-20.0, -20.0], [900.0, 300.0]]);
        assert_eq!(sketch.picked().len(), 3);
        board.erase_all(Instant::now());
        sketch.keep_up(&board);
        assert!(sketch.picked().is_empty());
    }

    #[test]
    fn ending_lets_go_of_everything_but_the_drawings() {
        let (sketch, board) = sketch("circle");
        circles(&sketch, &board);
        sketch.press([0.0, 0.0], 1.0);
        sketch.end();
        assert!(!sketch.is_on() && !sketch.pull([50.0, 50.0]));
        assert_eq!(board.shown_ids().len(), 3);
    }

    #[test]
    fn drawing_never_starts_with_the_eraser_and_a_color_puts_it_down() {
        let sketch = Sketch::new(SketchSettings {
            tool: "eraser".into(),
            ..SketchSettings::default()
        });
        sketch.start();
        assert_ne!(sketch.tool().act, Act::Erase);
        sketch.choose(tools::tool("eraser"));
        sketch.choose_color("Blue");
        assert_ne!(sketch.tool().act, Act::Erase);
        sketch.choose(tools::tool("arrow"));
        sketch.next_width();
        assert_eq!(sketch.tool().id, "arrow");
        assert_eq!(sketch.width(), WIDTHS[1]);
    }
}
