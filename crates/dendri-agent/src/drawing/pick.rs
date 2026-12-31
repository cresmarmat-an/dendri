/*!
    Finds drawings by where they are, so the user's eraser can point at one or
    pull a box over several.
*/

use super::{Drawing, Figure, Line, Spot, USUAL_LINE};

/// A box on the screen in pixels, as left, top, right and bottom.
pub type Area = [f32; 4];

impl Drawing {
    /// Whether `at` is on it, or within `reach` pixels of its lines.
    pub fn is_under(&self, at: Spot, reach: f32) -> bool {
        let Figure::Lines(lines) = &self.figure else {
            return holds(grown(self.bounds(), reach), at);
        };
        let thickness = self.style.thickness.unwrap_or(USUAL_LINE) * self.scale;
        let reach = reach + thickness / 2.0;
        lines
            .iter()
            .flat_map(pieces)
            .any(|(from, to)| distance(at, from, to) <= reach)
    }

    /// Whether `at` is inside one of its closed outlines.
    pub fn surrounds(&self, at: Spot) -> bool {
        let Figure::Lines(lines) = &self.figure else {
            return false;
        };
        lines
            .iter()
            .filter(|line| line.closed)
            .any(|line| inside(line, at))
    }

    /// Whether any part of it is in `area`. A box pulled inside a large circle does not touch it.
    pub fn is_in(&self, area: Area) -> bool {
        let Figure::Lines(lines) = &self.figure else {
            let [left, top, right, bottom] = self.bounds();
            return left <= area[2] && right >= area[0] && top <= area[3] && bottom >= area[1];
        };
        lines
            .iter()
            .flat_map(pieces)
            .any(|(from, to)| crosses(from, to, area))
    }
}

/// The straight pieces of a line, with the one that closes it.
fn pieces(line: &Line) -> impl Iterator<Item = (Spot, Spot)> + '_ {
    let closing = line
        .points
        .last()
        .zip(line.points.first())
        .filter(|_| line.closed)
        .map(|(last, first)| (*last, *first));
    line.points
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .chain(closing)
}

fn grown([left, top, right, bottom]: Area, by: f32) -> Area {
    [left - by, top - by, right + by, bottom + by]
}

fn holds([left, top, right, bottom]: Area, [x, y]: Spot) -> bool {
    x >= left && x <= right && y >= top && y <= bottom
}

/// How far `at` is from the straight piece between two points.
fn distance([x, y]: Spot, [from_x, from_y]: Spot, [to_x, to_y]: Spot) -> f32 {
    let (across, down) = (to_x - from_x, to_y - from_y);
    let length = across * across + down * down;
    let along = if length > 0.0 {
        (((x - from_x) * across + (y - from_y) * down) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - from_x - along * across).hypot(y - from_y - along * down)
}

/// Whether a closed line goes around `at`: a ray to the right crosses it an odd number of times.
fn inside(line: &Line, [x, y]: Spot) -> bool {
    pieces(line)
        .filter(|([from_x, from_y], [to_x, to_y])| {
            (from_y > &y) != (to_y > &y)
                && x < from_x + (y - from_y) / (to_y - from_y) * (to_x - from_x)
        })
        .count()
        % 2
        == 1
}

/** Whether any of the piece between two points is in `area`: what is left of
it after cutting off everything beyond each side. */
fn crosses(from: Spot, to: Spot, [left, top, right, bottom]: Area) -> bool {
    let (mut start, mut end) = (0.0_f32, 1.0_f32);
    for (from, to, low, high) in [(from[0], to[0], left, right), (from[1], to[1], top, bottom)] {
        let run = to - from;
        if run == 0.0 {
            if from < low || from > high {
                return false;
            }
            continue;
        }
        let (one, other) = ((low - from) / run, (high - from) / run);
        start = start.max(one.min(other));
        end = end.min(one.max(other));
    }
    start <= end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(points: Vec<Spot>, closed: bool) -> Drawing {
        let mut drawing = Drawing::new(
            "shape",
            Figure::Lines(vec![Line {
                points,
                closed,
                ..Line::default()
            }]),
        );
        drawing.style.thickness = Some(4.0);
        drawing
    }

    fn square() -> Drawing {
        drawing(
            vec![
                [100.0, 100.0],
                [300.0, 100.0],
                [300.0, 300.0],
                [100.0, 300.0],
            ],
            true,
        )
    }

    #[test]
    fn a_line_is_found_within_reach_of_its_edge_and_no_further() {
        let line = drawing(vec![[0.0, 0.0], [100.0, 0.0]], false);
        assert!(line.is_under([50.0, 9.0], 8.0));
        assert!(!line.is_under([50.0, 11.0], 8.0));
        assert!(!line.is_under([120.0, 0.0], 8.0));
        // The piece that closes the square counts too.
        assert!(square().is_under([100.0, 200.0], 1.0));
        assert!(!square().is_under([200.0, 200.0], 8.0));
    }

    #[test]
    fn a_closed_shape_surrounds_what_is_in_it() {
        assert!(square().surrounds([200.0, 200.0]));
        assert!(!square().surrounds([50.0, 200.0]));
        let open = drawing(vec![[0.0, 0.0], [100.0, 0.0], [50.0, 80.0]], false);
        assert!(!open.surrounds([50.0, 20.0]));
    }

    #[test]
    fn a_box_catches_what_it_touches() {
        assert!(square().is_in([50.0, 150.0, 120.0, 160.0]));
        assert!(square().is_in([0.0, 0.0, 400.0, 400.0]));
        assert!(!square().is_in([150.0, 150.0, 250.0, 250.0]));
        assert!(!square().is_in([310.0, 100.0, 400.0, 300.0]));
        // A long line through the box has neither end in it.
        let line = drawing(vec![[0.0, 0.0], [200.0, 200.0]], false);
        assert!(line.is_in([90.0, 90.0, 110.0, 110.0]));
        assert!(!line.is_in([150.0, 10.0, 190.0, 60.0]));
    }

    #[test]
    fn words_are_found_by_their_box() {
        let words = Drawing::new(
            "text",
            Figure::Text {
                at: [10.0, 10.0],
                text: "Hello".into(),
            },
        );
        assert!(words.is_under([20.0, 20.0], 0.0));
        assert!(words.is_in([0.0, 0.0, 15.0, 15.0]));
        assert!(!words.is_in([200.0, 200.0, 220.0, 220.0]));
    }
}
