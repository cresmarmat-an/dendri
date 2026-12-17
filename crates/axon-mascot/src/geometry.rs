use std::f32::consts::TAU;

/// A point in design units; the mascot is laid out in a `DESIGN_SIZE` square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    pub fn distance(self, other: Self) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    /// Rotates around `pivot` by `radians`, clockwise on screen (y points down).
    pub fn rotated(self, pivot: Self, radians: f32) -> Self {
        let (sin, cos) = radians.sin_cos();
        let dx = self.x - pivot.x;
        let dy = self.y - pivot.y;
        Self::new(pivot.x + dx * cos - dy * sin, pivot.y + dx * sin + dy * cos)
    }

    /// Scales away from `pivot`.
    pub fn scaled(self, pivot: Self, factor: f32) -> Self {
        Self::new(
            pivot.x + (self.x - pivot.x) * factor,
            pivot.y + (self.y - pivot.y) * factor,
        )
    }
}

/// Straight-alpha color with channels in 0..=1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        let unit = |value: u8| f32::from(value) / 255.0;
        Self::new(unit(r), unit(g), unit(b), unit(a))
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Self {
            a: alpha.clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn faded(self, factor: f32) -> Self {
        self.with_alpha(self.a * factor)
    }

    pub fn mix(self, other: Self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        let lerp = |from: f32, to: f32| from + (to - from) * t;
        Self::new(
            lerp(self.r, other.r),
            lerp(self.g, other.g),
            lerp(self.b, other.b),
            lerp(self.a, other.a),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

impl GradientStop {
    pub const fn new(offset: f32, color: Color) -> Self {
        Self { offset, color }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Radial {
        center: Point,
        radius: f32,
        stops: Vec<GradientStop>,
    },
    Linear {
        from: Point,
        to: Point,
        stops: Vec<GradientStop>,
    },
}

impl Paint {
    /// The paint's color at a point, used by renderers that shade per vertex.
    pub fn color_at(&self, point: Point) -> Color {
        match self {
            Paint::Solid(color) => *color,
            Paint::Radial {
                center,
                radius,
                stops,
            } => {
                let t = if *radius > f32::EPSILON {
                    point.distance(*center) / radius
                } else {
                    1.0
                };
                sample(stops, t)
            }
            Paint::Linear { from, to, stops } => {
                let axis = Point::new(to.x - from.x, to.y - from.y);
                let length_squared = axis.x * axis.x + axis.y * axis.y;
                let t = if length_squared > f32::EPSILON {
                    ((point.x - from.x) * axis.x + (point.y - from.y) * axis.y) / length_squared
                } else {
                    0.0
                };
                sample(stops, t)
            }
        }
    }
}

fn sample(stops: &[GradientStop], t: f32) -> Color {
    let Some(first) = stops.first() else {
        return Color::TRANSPARENT;
    };
    if t <= first.offset {
        return first.color;
    }
    for pair in stops.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if t <= end.offset {
            let span = (end.offset - start.offset).max(f32::EPSILON);
            return start.color.mix(end.color, (t - start.offset) / span);
        }
    }
    stops.last().map_or(Color::TRANSPARENT, |stop| stop.color)
}

/**
    One drawing operation. Filled outlines are closed and star-shaped around
    their centroid, which lets renderers triangulate them as a fan.
*/
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Fill {
        outline: Vec<Point>,
        paint: Paint,
    },
    Stroke {
        points: Vec<Point>,
        width: f32,
        color: Color,
        closed: bool,
    },
}

/// Outline of an ellipse, optionally rotated, as `segments` points.
pub fn ellipse(
    center: Point,
    radius_x: f32,
    radius_y: f32,
    rotation: f32,
    segments: usize,
) -> Vec<Point> {
    let count = segments.max(3);
    (0..count)
        .map(|index| {
            let angle = TAU * index as f32 / count as f32;
            let point = Point::new(
                center.x + radius_x * angle.cos(),
                center.y + radius_y * angle.sin(),
            );
            point.rotated(center, rotation)
        })
        .collect()
}

/// Points along a cubic Bezier curve, excluding the start point.
pub fn cubic(
    start: Point,
    control_a: Point,
    control_b: Point,
    end: Point,
    steps: usize,
) -> Vec<Point> {
    let count = steps.max(1);
    (1..=count)
        .map(|index| {
            let t = index as f32 / count as f32;
            let u = 1.0 - t;
            let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let points = [start, control_a, control_b, end];
            let x = weights
                .iter()
                .zip(points)
                .map(|(weight, point)| weight * point.x)
                .sum();
            let y = weights
                .iter()
                .zip(points)
                .map(|(weight, point)| weight * point.y)
                .sum();
            Point::new(x, y)
        })
        .collect()
}

/// Average of the outline's points, the fan center for renderers.
pub fn centroid(points: &[Point]) -> Point {
    if points.is_empty() {
        return Point::new(0.0, 0.0);
    }
    let count = points.len() as f32;
    let (x, y) = points
        .iter()
        .fold((0.0, 0.0), |(x, y), point| (x + point.x, y + point.y));
    Point::new(x / count, y / count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_clockwise_on_screen() {
        let rotated =
            Point::new(1.0, 0.0).rotated(Point::new(0.0, 0.0), std::f32::consts::FRAC_PI_2);
        assert!((rotated.x).abs() < 1e-5);
        assert!((rotated.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cubic_ends_at_end_point() {
        let points = cubic(
            Point::new(0.0, 0.0),
            Point::new(1.0, 2.0),
            Point::new(3.0, 2.0),
            Point::new(4.0, 0.0),
            8,
        );
        assert_eq!(points.len(), 8);
        assert_eq!(*points.last().unwrap(), Point::new(4.0, 0.0));
    }

    #[test]
    fn gradients_sample_and_clamp() {
        let black = Color::new(0.0, 0.0, 0.0, 1.0);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let paint = Paint::Radial {
            center: Point::new(0.0, 0.0),
            radius: 10.0,
            stops: vec![GradientStop::new(0.0, black), GradientStop::new(1.0, white)],
        };
        assert_eq!(paint.color_at(Point::new(0.0, 0.0)), black);
        assert_eq!(paint.color_at(Point::new(20.0, 0.0)), white);
        let middle = paint.color_at(Point::new(5.0, 0.0));
        assert!((middle.r - 0.5).abs() < 1e-4);
    }

    #[test]
    fn empty_gradient_is_transparent() {
        let paint = Paint::Linear {
            from: Point::new(0.0, 0.0),
            to: Point::new(1.0, 0.0),
            stops: vec![],
        };
        assert_eq!(paint.color_at(Point::new(0.5, 0.0)), Color::TRANSPARENT);
    }

    #[test]
    fn ellipse_has_requested_segments() {
        assert_eq!(ellipse(Point::new(0.0, 0.0), 2.0, 1.0, 0.0, 24).len(), 24);
        assert_eq!(ellipse(Point::new(0.0, 0.0), 2.0, 1.0, 0.0, 1).len(), 3);
    }
}
