/*!
    What the user draws themselves, to show Dendri something. Any shape whose
    outline follows from the pull of a pointer can be drawn this way.
*/

use dendri_core::Rgba;
use kurbo::{Point, Rect};

use super::shapes::{flatten, Axis, Build, Heads, Shape};
use super::{Author, Drawing, Figure, Line, Spot};

/// Shortest pull of the pointer that draws something, in points; less is a click.
const SHORTEST: f32 = 4.0;

/// The pen in the user's hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub color: Rgba,
    /// Line thickness in points.
    pub thickness: f32,
}

/** The drawing called `name` that a pull of the pointer through `spots` makes,
or nothing when it was too short or the shape is not drawn by pulling. `scale`
is how many pixels a point has there. It stays until the user's request is
answered. */
pub fn by_hand(name: &str, shape: &Shape, spots: &[Spot], ink: Ink, scale: f32) -> Option<Drawing> {
    let lines = outline(shape, spots, SHORTEST * scale)?;
    let mut drawing = Drawing::new(name, Figure::Lines(lines));
    drawing.by = Author::User;
    drawing.keep = true;
    drawing.scale = scale;
    drawing.style.color = Some(ink.color);
    drawing.style.thickness = Some(ink.thickness);
    Some(drawing)
}

fn outline(shape: &Shape, spots: &[Spot], shortest: f32) -> Option<Vec<Line>> {
    let far = |[x, y]: Spot, [other_x, other_y]: Spot| (x - other_x).hypot(y - other_y);
    let (first, last) = (*spots.first()?, *spots.last()?);
    let moved = spots.iter().any(|spot| far(first, *spot) >= shortest);
    if !moved {
        return None;
    }
    let point = |[x, y]: Spot| Point::new(f64::from(x), f64::from(y));
    let (from, to) = (point(first), point(last));
    let lines = match shape.build {
        Build::Around(outline) => flatten(&outline(Rect::from_points(from, to)), Heads::None),
        Build::Between(outline, heads) => {
            let axis = if (to.x - from.x).abs() >= (to.y - from.y).abs() {
                Axis::Across
            } else {
                Axis::Down
            };
            // Back where it began, a line has no length and an arrow no direction.
            if far(first, last) < shortest {
                return None;
            }
            flatten(&outline(from, to, axis), heads)
        }
        Build::Through(outline) => {
            let points: Vec<Point> = spots.iter().map(|spot| point(*spot)).collect();
            flatten(&outline(&points), Heads::None)
        }
        Build::Marker(_)
        | Build::Spotlight(_)
        | Build::Beside(_)
        | Build::Measure(_)
        | Build::Step
        | Build::Zoom
        | Build::Path
        | Build::Text
        | Build::Picture => return None,
    };
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::shapes::find;

    const INK: Ink = Ink {
        color: Rgba::new(220, 40, 40, 255),
        thickness: 4.0,
    };

    fn drawn(shape: &str, spots: &[Spot]) -> Option<Drawing> {
        by_hand(shape, find(shape).expect("a shape"), spots, INK, 1.0)
    }

    #[test]
    fn a_circle_fills_the_pull_whichever_way_it_goes() {
        let there = drawn("circle", &[[10.0, 20.0], [110.0, 70.0]]).expect("a circle");
        let back = drawn("circle", &[[110.0, 70.0], [10.0, 20.0]]).expect("a circle");
        for circle in [there, back] {
            assert_eq!(circle.by, Author::User);
            assert!(circle.keep);
            for (is, wanted) in circle.bounds().into_iter().zip([10.0, 20.0, 110.0, 70.0]) {
                assert!((is - wanted).abs() < 1.0, "{is} is not {wanted}");
            }
        }
    }

    #[test]
    fn an_arrow_points_at_where_the_pull_ends() {
        let arrow = drawn("arrow", &[[0.0, 0.0], [40.0, 9.0], [80.0, 60.0]]).expect("an arrow");
        let Figure::Lines(lines) = &arrow.figure else {
            panic!("an arrow is made of lines");
        };
        let line = lines.last().expect("a line");
        assert!(line.arrow_end);
        assert_eq!(line.points.last(), Some(&[80.0, 60.0]));
    }

    #[test]
    fn a_freehand_line_goes_through_every_spot() {
        let spots = [[0.0, 0.0], [30.0, 40.0], [60.0, 0.0], [0.0, 0.0]];
        let line = drawn("curve", &spots).expect("a line");
        assert!(line.is_under([30.0, 40.0], 1.0));
        assert!(line.is_under([60.0, 0.0], 1.0));
    }

    #[test]
    fn a_click_draws_nothing() {
        for shape in ["circle", "arrow", "curve"] {
            assert_eq!(drawn(shape, &[[5.0, 5.0]]), None, "{shape}");
            assert_eq!(drawn(shape, &[[5.0, 5.0], [6.0, 7.0]]), None, "{shape}");
            assert_eq!(drawn(shape, &[]), None, "{shape}");
        }
        assert_eq!(drawn("line", &[[0.0, 0.0], [50.0, 0.0], [1.0, 0.0]]), None);
        assert_eq!(drawn("text", &[[0.0, 0.0], [50.0, 50.0]]), None);
    }
}
