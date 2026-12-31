/*!
    What Dendri draws over the screen for the user: lines and shapes of any
    outline, text and pictures, each with its own color, thickness and size.

    `shapes` lists every shape by name, `read` turns a tool call into drawings
    in screen pixels, `link` joins drawings with lines that follow them, and
    `board` keeps them so they can be changed or erased later. `order` clears
    them on a plain request, without a model. The app draws what is on the
    board on a layer clicks pass through.

    The user draws on the same board, to show Dendri something: `by_hand` makes
    a drawing from the pull of their pointer, `pick` finds the ones their eraser
    is on, and `marks` paints theirs into the picture Dendri gets of the screen.
*/

mod board;
mod by_hand;
mod color;
mod color_names;
mod link;
pub mod marks;
mod order;
mod pick;
pub mod picture;
mod read;
pub mod shapes;

use std::sync::Arc;

use dendri_core::Rgba;

pub use board::{Board, Shown};
pub use by_hand::{by_hand, Ink};
pub use color::parse as parse_color;
pub use link::{End, Link};
pub use pick::Area;
pub use picture::Picture;
pub(crate) use read::{read_change, read_group, read_stay, style_schema};
pub use read::{read_item, Surface};

/// A point on the screen in physical pixels.
pub type Spot = [f32; 2];

/// One line of a drawing, already flattened to straight pieces.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub points: Vec<Spot>,
    /// The end joins the start, so the inside can be filled.
    pub closed: bool,
    pub arrow_start: bool,
    pub arrow_end: bool,
}

/// What stands behind a text label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backdrop {
    /// The note background from Settings, or the accent.
    #[default]
    Note,
    /// Nothing: bare letters with a thin edge so they read over anything.
    Clear,
    Color(Rgba),
}

/// What a drawing is made of.
#[derive(Debug, Clone, PartialEq)]
pub enum Figure {
    Lines(Vec<Line>),
    /// Text whose top left corner is at `at`.
    Text {
        at: Spot,
        text: String,
    },
    /// A picture filling the box from `top_left` with this size.
    Picture {
        top_left: Spot,
        size: Spot,
        picture: Arc<Picture>,
        /// The part of the screen it shows larger, as left, top, right and bottom.
        zoomed_from: Option<[f32; 4]>,
    },
}

/// Where the words beside a drawing go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Above,
    Right,
    Below,
}

/// How a drawing looks. What is not set follows the user's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub color: Option<Rgba>,
    /// Color inside closed shapes; `None` leaves them empty.
    pub fill: Option<Rgba>,
    /// Drawn with a marker pen: no line, and its color is the see-through fill.
    pub marker: bool,
    /// Filled like a note while it names no fill, so the words inside can be read.
    pub note_fill: bool,
    /// Line thickness in points.
    pub thickness: Option<f32>,
    /// Text height in points.
    pub text_size: Option<f32>,
    pub backdrop: Backdrop,
    pub dashed: bool,
    /// 0 to 1, over the whole drawing.
    pub opacity: f32,
    /// 0 to 1, how dark everything outside it becomes, for a spotlight.
    pub dim: Option<f32>,
    /// Rings travel out from it for a moment, to catch the eye.
    pub pulse: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: None,
            fill: None,
            marker: false,
            note_fill: false,
            thickness: None,
            text_size: None,
            backdrop: Backdrop::default(),
            dashed: false,
            opacity: 1.0,
            dim: None,
            pulse: false,
        }
    }
}

/// Who made a drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Author {
    #[default]
    Dendri,
    /// The user, to show Dendri something.
    User,
}

/// One thing on the board.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// Set by the board; stays the same when the drawing is changed.
    pub id: u64,
    pub by: Author,
    /// What the user and the model call it, such as "arrow 2".
    pub name: String,
    pub figure: Figure,
    pub style: Style,
    /// Words beside a shape; empty for none.
    pub label: String,
    pub label_side: Side,
    /// Words in its middle; empty for none.
    pub inside: String,
    /// Its number is the next one on the screen, unless it was given one.
    pub counts: bool,
    /// Drawings that share a group are changed and erased together; empty for none.
    pub group: String,
    /// The two things it joins, so it follows them.
    pub link: Option<Link>,
    /// Stays until it is erased, even when what is under it moves.
    pub keep: bool,
    /// Seconds it stays; `None` follows the user's setting.
    pub seconds: Option<f32>,
    /** A box Dendri puts around what it is about to use, rather than something
    drawn for its own sake. Hidden when the user turned the pointer off. */
    pub hint: bool,
    /// Screen pixels per point where it was drawn, to size its text in pixels.
    pub scale: f32,
}

/// Rough width of one letter, as a share of the text's height.
const LETTER_WIDTH: f32 = 0.55;
/// Height of text that sets none, in points.
pub const USUAL_TEXT: f32 = 16.0;
/// Thickness taken for a line that sets none, in points, where the user's own is not at hand.
const USUAL_LINE: f32 = 2.5;
/// Length of an arrow head, as a share of the line's thickness and in points beside that.
pub const HEAD: (f32, f32) = (2.4, 7.0);
/// Half the width of an arrow head, as a share of its length.
pub const HEAD_SPREAD: f32 = 0.48;

impl Drawing {
    /// A drawing with nothing set but its figure, before the board names it.
    pub fn new(name: &str, figure: Figure) -> Self {
        Self {
            id: 0,
            by: Author::default(),
            name: name.to_owned(),
            figure,
            style: Style::default(),
            label: String::new(),
            label_side: Side::default(),
            inside: String::new(),
            counts: false,
            group: String::new(),
            link: None,
            keep: false,
            seconds: None,
            hint: false,
            scale: 1.0,
        }
    }

    /// The box around it, as left, top, right and bottom. Text is estimated.
    pub fn bounds(&self) -> [f32; 4] {
        match &self.figure {
            Figure::Lines(lines) => {
                let mut points = lines.iter().flat_map(|line| line.points.iter());
                let Some(first) = points.next() else {
                    return [0.0; 4];
                };
                points.fold(
                    [first[0], first[1], first[0], first[1]],
                    |[left, top, right, bottom], [x, y]| {
                        [left.min(*x), top.min(*y), right.max(*x), bottom.max(*y)]
                    },
                )
            }
            Figure::Text { at, text } => {
                let height = self.style.text_size.unwrap_or(USUAL_TEXT) * self.scale;
                let widest = text
                    .lines()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or_default() as f32;
                let rows = text.lines().count().max(1) as f32;
                [
                    at[0],
                    at[1],
                    at[0] + widest * height * LETTER_WIDTH,
                    at[1] + rows * height * 1.3,
                ]
            }
            Figure::Picture { top_left, size, .. } => [
                top_left[0],
                top_left[1],
                top_left[0] + size[0],
                top_left[1] + size[1],
            ],
        }
    }

    /// The box around everything it is about: with a zoom, also the part of the screen it shows.
    pub fn footprint(&self) -> [f32; 4] {
        let bounds = self.bounds();
        match &self.figure {
            Figure::Picture {
                zoomed_from: Some(from),
                ..
            } => around(bounds, *from),
            _ => bounds,
        }
    }

    /// Where the pen starts: the first point drawn.
    pub fn start(&self) -> Spot {
        match &self.figure {
            Figure::Lines(lines) => lines
                .iter()
                .find_map(|line| line.points.first().copied())
                .unwrap_or_default(),
            Figure::Text { at, .. } => *at,
            Figure::Picture { top_left, .. } => *top_left,
        }
    }

    /// Moves every point by `by` pixels.
    pub fn shift(&mut self, by: Spot) {
        self.map(|[x, y]| [x + by[0], y + by[1]]);
    }

    /// Makes it `factor` times as large, seen from `middle`, text and lines included.
    pub fn grow(&mut self, factor: f32, [middle_x, middle_y]: Spot) {
        self.map(|[x, y]| {
            [
                middle_x + (x - middle_x) * factor,
                middle_y + (y - middle_y) * factor,
            ]
        });
        if let Figure::Picture { size, .. } = &mut self.figure {
            *size = [size[0] * factor, size[1] * factor];
        }
        if matches!(self.figure, Figure::Text { .. }) {
            let size = self.style.text_size.unwrap_or(USUAL_TEXT);
            self.style.text_size = Some(size * factor);
        }
    }

    /** Turns it around `middle`, clockwise. Words and pictures stay level and
    only move along, so they can still be read. */
    pub fn turn(&mut self, degrees: f32, [middle_x, middle_y]: Spot) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turned = |[x, y]: Spot| {
            let (across, down) = (x - middle_x, y - middle_y);
            [
                middle_x + across * cos - down * sin,
                middle_y + across * sin + down * cos,
            ]
        };
        if matches!(self.figure, Figure::Lines(_)) {
            self.map(turned);
            return;
        }
        let from = center_of(self.bounds());
        let to = turned(from);
        self.shift([to[0] - from[0], to[1] - from[1]]);
    }

    fn map(&mut self, change: impl Fn(Spot) -> Spot) {
        match &mut self.figure {
            Figure::Lines(lines) => {
                for point in lines.iter_mut().flat_map(|line| line.points.iter_mut()) {
                    *point = change(*point);
                }
            }
            Figure::Text { at, .. } => *at = change(*at),
            Figure::Picture { top_left, .. } => *top_left = change(*top_left),
        }
    }
}

/// The smallest box around two boxes, each as left, top, right and bottom.
fn around(one: [f32; 4], other: [f32; 4]) -> [f32; 4] {
    [
        one[0].min(other[0]),
        one[1].min(other[1]),
        one[2].max(other[2]),
        one[3].max(other[3]),
    ]
}

/// The middle of a box given as left, top, right and bottom.
pub(crate) fn center_of([left, top, right, bottom]: [f32; 4]) -> Spot {
    [(left + right) / 2.0, (top + bottom) / 2.0]
}

/// Where the drawing called `name` is among ones not put up yet; the last one wins.
pub(crate) fn place_of(drawings: &[Drawing], name: &str) -> Option<[f32; 4]> {
    let drawing = drawings
        .iter()
        .rev()
        .find(|drawing| drawing.name.eq_ignore_ascii_case(name.trim()))?;
    Some(drawing.bounds())
}

/// The middle of the box around all of `drawings`.
pub(crate) fn middle_of(drawings: &[Drawing]) -> Spot {
    drawings
        .iter()
        .map(Drawing::bounds)
        .reduce(around)
        .map(center_of)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Drawing {
        Drawing::new(
            "box",
            Figure::Lines(vec![Line {
                points: vec![[10.0, 10.0], [30.0, 10.0], [30.0, 50.0], [10.0, 50.0]],
                closed: true,
                ..Line::default()
            }]),
        )
    }

    #[test]
    fn growing_keeps_the_middle_where_it_is() {
        let mut drawing = square();
        let middle = middle_of(std::slice::from_ref(&drawing));
        drawing.grow(2.0, middle);
        assert_eq!(center_of(drawing.bounds()), middle);
        assert_eq!(drawing.bounds(), [0.0, -10.0, 40.0, 70.0]);
    }

    #[test]
    fn text_and_pictures_grow_with_their_own_size() {
        let mut text = Drawing::new(
            "text",
            Figure::Text {
                at: [5.0, 5.0],
                text: "Hi".into(),
            },
        );
        text.style.text_size = Some(20.0);
        text.grow(1.5, [5.0, 5.0]);
        assert_eq!(text.style.text_size, Some(30.0));
        let mut picture = Drawing::new(
            "image",
            Figure::Picture {
                top_left: [0.0, 0.0],
                size: [100.0, 50.0],
                picture: Arc::new(Picture::solid(2, 1, [1, 2, 3, 255])),
                zoomed_from: Some([-40.0, 10.0, -20.0, 20.0]),
            },
        );
        picture.grow(0.5, [50.0, 25.0]);
        assert_eq!(picture.bounds(), [25.0, 12.5, 75.0, 37.5]);
        assert_eq!(picture.footprint(), [-40.0, 10.0, 75.0, 37.5]);
    }

    #[test]
    fn a_quarter_turn_lays_a_tall_box_on_its_side_and_keeps_words_level() {
        let mut drawing = square();
        drawing.turn(90.0, [20.0, 30.0]);
        for (is, wanted) in drawing.bounds().into_iter().zip([0.0, 20.0, 40.0, 40.0]) {
            assert!((is - wanted).abs() < 0.001, "{is} is not {wanted}");
        }
        let mut words = Drawing::new(
            "text",
            Figure::Text {
                at: [0.0, 0.0],
                text: "Hi".into(),
            },
        );
        let [_, _, width, height] = words.bounds();
        words.turn(180.0, [0.0, 0.0]);
        let [left, top, ..] = words.bounds();
        assert!((left + width).abs() < 0.001 && (top + height).abs() < 0.001);
    }

    #[test]
    fn an_empty_drawing_has_empty_bounds() {
        let nothing = Drawing::new("path", Figure::Lines(Vec::new()));
        assert_eq!(nothing.bounds(), [0.0; 4]);
        assert_eq!(nothing.start(), [0.0, 0.0]);
    }

    #[test]
    fn shifting_moves_every_point() {
        let mut drawing = square();
        drawing.shift([5.0, -5.0]);
        assert_eq!(drawing.bounds(), [15.0, 5.0, 35.0, 45.0]);
        assert_eq!(drawing.start(), [15.0, 5.0]);
    }
}
