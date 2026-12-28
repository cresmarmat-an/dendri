/*!
    Lines that join two things: where each end meets its box, and how the line
    is drawn again when a drawing it joins was moved or resized.
*/

use kurbo::{Point, Rect};

use super::shapes::{self, Axis, Build, Heads};
use super::Line;

/// What one end of a line is joined to.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// Another drawing, by name.
    Drawing(String),
    /// A place on the screen, as left, top, right and bottom.
    Place([f64; 4]),
}

/// A line that follows what it joins.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The shape drawn between the two ends.
    pub shape: &'static str,
    pub from: End,
    pub to: End,
    /// Space left between the line and each box, in pixels.
    pub gap: f64,
}

impl Link {
    /// Whether an end is joined to the drawing called `name`.
    pub fn joins(&self, name: &str) -> bool {
        [&self.from, &self.to]
            .into_iter()
            .any(|end| matches!(end, End::Drawing(joined) if joined.eq_ignore_ascii_case(name)))
    }

    /// Follows a drawing that got the name `new` when it was put up.
    pub fn rename(&mut self, old: &str, new: &str) {
        for end in [&mut self.from, &mut self.to] {
            if matches!(end, End::Drawing(name) if name.eq_ignore_ascii_case(old)) {
                *end = End::Drawing(new.to_owned());
            }
        }
    }

    /// The line as it runs now, with `place` answering the box around a drawing.
    pub fn lines(&self, place: impl Fn(&str) -> Option<[f32; 4]>) -> Option<Vec<Line>> {
        let boxed = |end: &End| match end {
            End::Drawing(name) => place(name).map(|sides| sides.map(f64::from)),
            End::Place(sides) => Some(*sides),
        };
        let boxed =
            |end| boxed(end).map(|[left, top, right, bottom]| Rect::new(left, top, right, bottom));
        let (from, to, axis) = meet(boxed(&self.from)?, boxed(&self.to)?, self.gap);
        let (outline, heads) = match shapes::find(self.shape)?.build {
            Build::Between(outline, heads) => (outline, heads),
            Build::Measure(outline) => (outline, Heads::None),
            _ => return None,
        };
        Some(shapes::flatten(&outline(from, to, axis), heads))
    }
}

/** Where a line between two boxes leaves the first and reaches the second: the
middles of the sides that face each other, `gap` away from them. Boxes that
overlap are joined middle to middle. */
fn meet(from: Rect, to: Rect, gap: f64) -> (Point, Point, Axis) {
    let across = (to.x0 - from.x1).max(from.x0 - to.x1);
    let down = (to.y0 - from.y1).max(from.y0 - to.y1);
    let axis = if across >= down {
        Axis::Across
    } else {
        Axis::Down
    };
    let room = across.max(down);
    if room <= 0.0 {
        return (from.center(), to.center(), axis);
    }
    // A bare point has no side to keep away from, and boxes close together keep less.
    let gap_of = |area: Rect| {
        if area.area() > 0.0 {
            gap.min(room / 4.0)
        } else {
            0.0
        }
    };
    let side = |area: Rect, other: Rect| {
        let middle = area.center();
        let gap = gap_of(area);
        match axis {
            Axis::Across if other.x0 >= area.x1 => Point::new(area.x1 + gap, middle.y),
            Axis::Across => Point::new(area.x0 - gap, middle.y),
            Axis::Down if other.y0 >= area.y1 => Point::new(middle.x, area.y1 + gap),
            Axis::Down => Point::new(middle.x, area.y0 - gap),
        }
    };
    (side(from, to), side(to, from), axis)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Rect = Rect::new(0.0, 0.0, 100.0, 40.0);

    #[test]
    fn a_line_meets_the_sides_that_face_each_other() {
        let right = Rect::new(200.0, 100.0, 300.0, 140.0);
        assert_eq!(
            meet(LEFT, right, 4.0),
            (
                Point::new(104.0, 20.0),
                Point::new(196.0, 120.0),
                Axis::Across
            )
        );
        let below = Rect::new(20.0, 200.0, 120.0, 240.0);
        assert_eq!(
            meet(below, LEFT, 4.0),
            (Point::new(70.0, 196.0), Point::new(50.0, 44.0), Axis::Down)
        );
        let point = Rect::new(300.0, 20.0, 300.0, 20.0);
        assert_eq!(meet(LEFT, point, 4.0).1, Point::new(300.0, 20.0));
        let over = Rect::new(50.0, 10.0, 150.0, 50.0);
        assert_eq!(meet(LEFT, over, 4.0).0, LEFT.center());
    }

    #[test]
    fn a_link_is_drawn_where_its_drawings_are_now() {
        let mut link = Link {
            shape: "connector",
            from: End::Drawing("box".into()),
            to: End::Place([300.0, 0.0, 400.0, 40.0]),
            gap: 0.0,
        };
        assert!(link.joins("Box") && !link.joins("cloud"));
        link.rename("box", "box 2");
        let lines = link
            .lines(|name| (name == "box 2").then_some([0.0, 0.0, 100.0, 40.0]))
            .expect("both ends are there");
        assert_eq!(lines[0].points.first(), Some(&[100.0, 20.0]));
        assert_eq!(lines[0].points.last(), Some(&[300.0, 20.0]));
        assert!(lines[0].arrow_end);
        assert_eq!(link.lines(|_| None), None, "a drawing it joins is gone");
    }
}
