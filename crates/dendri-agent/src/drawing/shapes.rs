/*!
    Every shape Dendri can draw, by name. A new one is one entry in `SHAPES`
    with the function that makes its outline; the tool's schema, its help text
    and the drawing itself follow from the list.
*/

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use kurbo::{BezPath, Ellipse, PathEl, Point, Rect, RoundedRect, Shape as _, Vec2};

use super::Line;

/// How far a flattened curve may stray from the true one, in pixels.
const TOLERANCE: f64 = 0.25;
/// Most points one drawing keeps, so a runaway path cannot fill the memory.
pub const MOST_POINTS: usize = 12_000;
/// Rounding of a rounded box's corners, as a share of its shorter side.
const CORNER_SHARE: f64 = 0.22;
/// How far an arrow bends sideways, as a share of its length.
const BEND_SHARE: f64 = 0.22;
/// How far a star's inner corners sit from its middle, as a share of the outer ones.
const STAR_INNER: f64 = 0.44;

/// What a shape's outline is made from.
#[derive(Clone, Copy)]
pub enum Build {
    /// Fits the box given by `x`, `y`, `width` and `height`, or around a control.
    Around(fn(Rect) -> BezPath),
    /// Goes from `x`, `y` to `to_x`, `to_y`, or points at a control.
    Between(fn(Point, Point) -> BezPath, Heads),
    /// Goes through `points` in order.
    Through(fn(&[Point]) -> BezPath),
    /// Follows `path`, SVG path data.
    Path,
    /// Shows `text`.
    Text,
    /// Shows the picture in `file`.
    Picture,
}

/// Which ends of a line carry an arrow head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heads {
    None,
    End,
    Both,
}

pub struct Shape {
    pub name: &'static str,
    pub build: Build,
}

impl Shape {
    /// The places it needs, in the words of the `draw` tool.
    pub fn takes(&self) -> &'static str {
        match self.build {
            Build::Around(_) => "x, y, width, height",
            Build::Between(..) => "x, y, to_x, to_y",
            Build::Through(_) => "points",
            Build::Path => "path",
            Build::Text => "text, x, y",
            Build::Picture => "file, x, y and maybe width or height",
        }
    }
}

pub const SHAPES: &[Shape] = &[
    Shape {
        name: "box",
        build: Build::Around(|area| area.to_path(TOLERANCE)),
    },
    Shape {
        name: "rounded_box",
        build: Build::Around(rounded_box),
    },
    Shape {
        name: "circle",
        build: Build::Around(ellipse),
    },
    Shape {
        name: "triangle",
        build: Build::Around(triangle),
    },
    Shape {
        name: "diamond",
        build: Build::Around(diamond),
    },
    Shape {
        name: "hexagon",
        build: Build::Around(|area| regular(area, 6, 0.0)),
    },
    Shape {
        name: "star",
        build: Build::Around(star),
    },
    Shape {
        name: "heart",
        build: Build::Around(heart),
    },
    Shape {
        name: "speech_bubble",
        build: Build::Around(speech_bubble),
    },
    Shape {
        name: "check",
        build: Build::Around(check),
    },
    Shape {
        name: "cross",
        build: Build::Around(cross),
    },
    Shape {
        name: "underline",
        build: Build::Around(underline),
    },
    Shape {
        name: "scribble",
        build: Build::Around(scribble),
    },
    Shape {
        name: "line",
        build: Build::Between(straight, Heads::None),
    },
    Shape {
        name: "arrow",
        build: Build::Between(straight, Heads::End),
    },
    Shape {
        name: "double_arrow",
        build: Build::Between(straight, Heads::Both),
    },
    Shape {
        name: "curved_arrow",
        build: Build::Between(bent, Heads::End),
    },
    Shape {
        name: "polyline",
        build: Build::Through(|points| joined(points, false)),
    },
    Shape {
        name: "polygon",
        build: Build::Through(|points| joined(points, true)),
    },
    Shape {
        name: "curve",
        build: Build::Through(smooth),
    },
    Shape {
        name: "path",
        build: Build::Path,
    },
    Shape {
        name: "text",
        build: Build::Text,
    },
    Shape {
        name: "image",
        build: Build::Picture,
    },
];

/// The shape called `name`, in any case and with spaces or underscores.
pub fn find(name: &str) -> Option<&'static Shape> {
    let wanted = name.trim().to_lowercase().replace([' ', '-'], "_");
    let wanted = match wanted.as_str() {
        // Words people and models use for the same shapes.
        "rectangle" | "rect" | "square" => "box",
        "ellipse" | "oval" => "circle",
        "note" | "label" => "text",
        "picture" | "photo" => "image",
        "freehand" => "path",
        "checkmark" | "tick" => "check",
        "x" => "cross",
        other => other,
    };
    SHAPES.iter().find(|shape| shape.name == wanted)
}

/// Flattens an outline to lines, in pixels. Stops at `MOST_POINTS`.
pub fn flatten(path: &BezPath, heads: Heads) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut count = 0_usize;
    let spot = |point: Point| [point.x as f32, point.y as f32];
    kurbo::flatten(path.iter(), TOLERANCE, |element| {
        if count >= MOST_POINTS {
            return;
        }
        count += 1;
        match element {
            PathEl::MoveTo(point) => lines.push(Line {
                points: vec![spot(point)],
                ..Line::default()
            }),
            PathEl::LineTo(point) => {
                // Drawing on after a closed part starts again where that part began.
                let restart = lines
                    .last()
                    .filter(|line| line.closed)
                    .and_then(|line| line.points.first().copied());
                if let Some(start) = restart {
                    lines.push(Line {
                        points: vec![start],
                        ..Line::default()
                    });
                }
                if let Some(line) = lines.last_mut() {
                    line.points.push(spot(point));
                }
            }
            PathEl::ClosePath => {
                if let Some(line) = lines.last_mut() {
                    line.closed = true;
                    if line.points.len() > 1 && line.points.first() == line.points.last() {
                        line.points.pop();
                    }
                }
            }
            // `flatten` turns every curve into lines.
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
        }
    });
    lines.retain(|line| line.points.len() > 1);
    if let Some(first) = lines.first_mut() {
        first.arrow_start = heads == Heads::Both;
    }
    if let Some(last) = lines.last_mut() {
        last.arrow_end = heads != Heads::None;
    }
    lines
}

fn joined(points: &[Point], closed: bool) -> BezPath {
    let mut path = BezPath::new();
    for (index, point) in points.iter().enumerate() {
        if index == 0 {
            path.move_to(*point);
        } else {
            path.line_to(*point);
        }
    }
    if closed && points.len() > 1 {
        path.close_path();
    }
    path
}

/// A smooth curve through every point, as a pen would join them.
fn smooth(points: &[Point]) -> BezPath {
    let mut path = BezPath::new();
    let Some(first) = points.first() else {
        return path;
    };
    path.move_to(*first);
    let at = |index: isize| {
        let last = points.len() as isize - 1;
        points[index.clamp(0, last) as usize]
    };
    for index in 0..points.len().saturating_sub(1) {
        let index = index as isize;
        let (before, from, to, after) = (at(index - 1), at(index), at(index + 1), at(index + 2));
        // Catmull-Rom tangents written as Bezier handles.
        path.curve_to(from + (to - before) / 6.0, to - (after - from) / 6.0, to);
    }
    path
}

fn straight(from: Point, to: Point) -> BezPath {
    joined(&[from, to], false)
}

fn bent(from: Point, to: Point) -> BezPath {
    let along = to - from;
    let sideways = Vec2::new(along.y, -along.x) * BEND_SHARE;
    let mut path = BezPath::new();
    path.move_to(from);
    path.quad_to(from.lerp(to, 0.5) + sideways * 2.0, to);
    path
}

fn rounded_box(area: Rect) -> BezPath {
    let corner = area.width().min(area.height()) * CORNER_SHARE;
    RoundedRect::from_rect(area, corner).to_path(TOLERANCE)
}

fn ellipse(area: Rect) -> BezPath {
    Ellipse::from_rect(area).to_path(TOLERANCE)
}

/// A point of the box, each side running from 0 to 1.
fn within(area: Rect, x: f64, y: f64) -> Point {
    Point::new(area.x0 + area.width() * x, area.y0 + area.height() * y)
}

fn triangle(area: Rect) -> BezPath {
    joined(
        &[
            within(area, 0.5, 0.0),
            within(area, 1.0, 1.0),
            within(area, 0.0, 1.0),
        ],
        true,
    )
}

fn diamond(area: Rect) -> BezPath {
    regular(area, 4, -FRAC_PI_2)
}

/// A regular polygon stretched to the box, its first corner at `turn` radians.
fn regular(area: Rect, corners: usize, turn: f64) -> BezPath {
    let points: Vec<Point> = (0..corners)
        .map(|corner| {
            let angle = turn + TAU * corner as f64 / corners as f64;
            within(area, 0.5 + 0.5 * angle.cos(), 0.5 + 0.5 * angle.sin())
        })
        .collect();
    joined(&points, true)
}

fn star(area: Rect) -> BezPath {
    const TIPS: usize = 5;
    let points: Vec<Point> = (0..TIPS * 2)
        .map(|corner| {
            let reach = if corner % 2 == 0 {
                0.5
            } else {
                0.5 * STAR_INNER
            };
            let angle = -FRAC_PI_2 + PI * corner as f64 / TIPS as f64;
            within(area, 0.5 + reach * angle.cos(), 0.5 + reach * angle.sin())
        })
        .collect();
    joined(&points, true)
}

fn heart(area: Rect) -> BezPath {
    let at = |x, y| within(area, x, y);
    let mut path = BezPath::new();
    path.move_to(at(0.5, 0.28));
    path.curve_to(at(0.5, 0.1), at(0.36, 0.0), at(0.25, 0.0));
    path.curve_to(at(0.1, 0.0), at(0.0, 0.12), at(0.0, 0.3));
    path.curve_to(at(0.0, 0.58), at(0.28, 0.78), at(0.5, 1.0));
    path.curve_to(at(0.72, 0.78), at(1.0, 0.58), at(1.0, 0.3));
    path.curve_to(at(1.0, 0.12), at(0.9, 0.0), at(0.75, 0.0));
    path.curve_to(at(0.64, 0.0), at(0.5, 0.1), at(0.5, 0.28));
    path.close_path();
    path
}

fn speech_bubble(area: Rect) -> BezPath {
    let at = |x, y| within(area, x, y);
    let mut path = BezPath::new();
    path.move_to(at(0.12, 0.0));
    path.line_to(at(0.88, 0.0));
    path.quad_to(at(1.0, 0.0), at(1.0, 0.16));
    path.line_to(at(1.0, 0.62));
    path.quad_to(at(1.0, 0.78), at(0.88, 0.78));
    path.line_to(at(0.42, 0.78));
    path.line_to(at(0.2, 1.0));
    path.line_to(at(0.24, 0.78));
    path.line_to(at(0.12, 0.78));
    path.quad_to(at(0.0, 0.78), at(0.0, 0.62));
    path.line_to(at(0.0, 0.16));
    path.quad_to(at(0.0, 0.0), at(0.12, 0.0));
    path.close_path();
    path
}

fn check(area: Rect) -> BezPath {
    joined(
        &[
            within(area, 0.0, 0.55),
            within(area, 0.36, 1.0),
            within(area, 1.0, 0.0),
        ],
        false,
    )
}

fn cross(area: Rect) -> BezPath {
    let mut path = straight(within(area, 0.0, 0.0), within(area, 1.0, 1.0));
    path.extend(straight(within(area, 1.0, 0.0), within(area, 0.0, 1.0)));
    path
}

/// A slightly wavy line under the box, as one drawn by hand would be.
fn underline(area: Rect) -> BezPath {
    let sag = (area.width() * 0.015).clamp(1.5, 6.0);
    let mut path = BezPath::new();
    path.move_to(within(area, 0.0, 1.0));
    path.curve_to(
        within(area, 0.3, 1.0) + Vec2::new(0.0, sag),
        within(area, 0.7, 1.0) - Vec2::new(0.0, sag),
        within(area, 1.0, 1.0),
    );
    path
}

/// Back and forth over the box, like crossing something out with a marker.
fn scribble(area: Rect) -> BezPath {
    const STROKES: usize = 9;
    let points: Vec<Point> = (0..=STROKES)
        .map(|stroke| {
            let x = stroke as f64 / STROKES as f64;
            within(area, x, if stroke % 2 == 0 { 1.0 } else { 0.0 })
        })
        .collect();
    smooth(&points)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(100.0, 50.0, 300.0, 150.0);

    #[test]
    fn names_are_unique_and_other_words_find_the_same_shapes() {
        for (index, shape) in SHAPES.iter().enumerate() {
            assert!(!SHAPES[..index].iter().any(|other| other.name == shape.name));
            assert_eq!(find(shape.name).map(|found| found.name), Some(shape.name));
        }
        assert_eq!(
            find("Curved arrow").map(|shape| shape.name),
            Some("curved_arrow")
        );
        assert_eq!(find("oval").map(|shape| shape.name), Some("circle"));
        assert!(find("dodecahedron").is_none());
    }

    #[test]
    fn shapes_around_a_box_fill_it_and_stay_inside() {
        for shape in SHAPES {
            let Build::Around(outline) = shape.build else {
                continue;
            };
            let lines = flatten(&outline(AREA), Heads::None);
            let points: Vec<[f32; 2]> = lines.iter().flat_map(|line| line.points.clone()).collect();
            assert!(points.len() > 1, "{} is empty", shape.name);
            for [x, y] in &points {
                assert!(
                    (99.0..=301.0).contains(x) && (49.0..=157.0).contains(y),
                    "{} leaves its box at {x}, {y}",
                    shape.name
                );
            }
            let widest = points.iter().fold(0.0_f32, |most, [x, _]| most.max(*x));
            assert!(widest > 270.0, "{} is too narrow: {widest}", shape.name);
        }
    }

    #[test]
    fn arrows_carry_heads_at_the_right_ends() {
        let path = straight(Point::new(0.0, 0.0), Point::new(10.0, 0.0));
        let one = flatten(&path, Heads::End);
        assert!(!one[0].arrow_start && one[0].arrow_end);
        let both = flatten(&path, Heads::Both);
        assert!(both[0].arrow_start && both[0].arrow_end);
        assert!(!flatten(&path, Heads::None)[0].arrow_end);
    }

    #[test]
    fn a_smooth_curve_goes_through_its_points() {
        let points = [
            Point::new(0.0, 0.0),
            Point::new(50.0, 80.0),
            Point::new(100.0, 0.0),
        ];
        let lines = flatten(&smooth(&points), Heads::None);
        for wanted in points {
            let near = lines[0]
                .points
                .iter()
                .any(|[x, y]| (f64::from(*x) - wanted.x).hypot(f64::from(*y) - wanted.y) < 0.5);
            assert!(near, "the curve misses {wanted:?}");
        }
        assert!(flatten(&smooth(&[]), Heads::None).is_empty());
        assert!(flatten(&smooth(&points[..1]), Heads::None).is_empty());
    }

    #[test]
    fn closed_parts_drop_their_repeated_end_and_later_lines_start_anew() {
        let path = BezPath::from_svg("M0 0 L10 0 L10 10 L0 0 Z L5 5").expect("valid path data");
        let lines = flatten(&path, Heads::None);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].closed);
        assert_eq!(lines[0].points.len(), 3);
        assert_eq!(lines[1].points, vec![[0.0, 0.0], [5.0, 5.0]]);
    }

    #[test]
    fn a_runaway_path_is_cut_off() {
        let points: Vec<Point> = (0..MOST_POINTS * 2)
            .map(|index| Point::new(index as f64, (index % 7) as f64))
            .collect();
        let lines = flatten(&joined(&points, false), Heads::None);
        assert_eq!(lines[0].points.len(), MOST_POINTS);
    }
}
