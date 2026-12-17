use std::f32::consts::{PI, TAU};

use crate::geometry::{cubic, ellipse, Color, GradientStop, Paint, Point, Shape};

/// Side of the square the mascot is designed in. Renderers scale from here.
pub const DESIGN_SIZE: f32 = 256.0;

const BODY_CENTER: Point = Point::new(128.0, 138.0);
const BODY_RADIUS: f32 = 60.0;
const ELLIPSE_SEGMENTS: usize = 64;
const SMALL_SEGMENTS: usize = 24;
const CURVE_STEPS: usize = 24;
const BLINK_PERIOD: f32 = 4.3;
const BLINK_LENGTH: f32 = 0.16;

/// What Ion is doing, which drives every animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mood {
    #[default]
    Idle,
    Listening,
    Thinking,
    Working,
    Paused,
    Error,
    Done,
}

/// One frame of the mascot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub mood: Mood,
    /// Seconds since start, drives the looping motion.
    pub time: f32,
    /// Seconds since `mood` last changed, drives one-shot motion such as a shake.
    pub mood_age: f32,
    /// Where the eyes look, each axis in -1..=1.
    pub look: Point,
    /// 0..=1, how much the pointer is over the mascot.
    pub hover: f32,
    /// 0..=1, how far the mascot is pressed in.
    pub press: f32,
}

impl Pose {
    pub fn still(mood: Mood) -> Self {
        Self {
            mood,
            time: 0.0,
            mood_age: 10.0,
            look: Point::new(0.0, 0.0),
            hover: 0.0,
            press: 0.0,
        }
    }
}

/// Colors for each part, normally taken from the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub body_light: Color,
    pub body: Color,
    pub body_dark: Color,
    pub limb: Color,
    pub limb_light: Color,
    pub spark: Color,
    pub spark_core: Color,
    pub eye: Color,
    pub eye_shine: Color,
    pub cheek: Color,
    pub highlight: Color,
    pub ground: Color,
    pub paused: Color,
    pub error: Color,
    pub ring: Color,
}

/// Motion values derived once per frame from the pose.
struct Motion {
    center: Point,
    squash_x: f32,
    squash_y: f32,
    lift: f32,
    tint: Option<(Color, f32)>,
    signal: f32,
}

/// Draws Ion for one frame, back to front, in `DESIGN_SIZE` units.
pub fn draw(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    let motion = motion(pose, palette);
    let mut shapes = Vec::with_capacity(48);
    ground_shadow(&mut shapes, &motion, palette);
    rings(&mut shapes, pose, &motion, palette);
    tail(&mut shapes, pose, &motion, palette);
    dendrites(&mut shapes, pose, &motion, palette);
    body(&mut shapes, &motion, palette);
    face(&mut shapes, pose, &motion, palette);
    effects(&mut shapes, pose, &motion, palette);
    let zoom = 1.0 + 0.045 * pose.hover.clamp(0.0, 1.0);
    if (zoom - 1.0).abs() > f32::EPSILON {
        let pivot = Point::new(DESIGN_SIZE / 2.0, DESIGN_SIZE / 2.0);
        shapes
            .iter_mut()
            .for_each(|shape| scale_shape(shape, pivot, zoom));
    }
    shapes
}

fn motion(pose: &Pose, palette: &Palette) -> Motion {
    let time = pose.time;
    let age = pose.mood_age.max(0.0);
    let breath_speed = match pose.mood {
        Mood::Working => 2.4,
        Mood::Listening | Mood::Thinking => 1.4,
        Mood::Paused => 0.6,
        _ => 1.0,
    };
    let breath = (time * TAU / 3.2 * breath_speed).sin();
    let press = pose.press.clamp(0.0, 1.0);
    let mut lift = 4.0 * pose.hover.clamp(0.0, 1.0);
    let mut shake = 0.0;
    match pose.mood {
        Mood::Working => lift += 5.0 * (time * 6.0).sin().abs(),
        Mood::Done if age < 0.7 => lift += 18.0 * (age / 0.7 * PI).sin(),
        Mood::Error => shake = 7.0 * (age * 42.0).sin() * (-age * 4.0).exp(),
        _ => {}
    }
    let tint = match pose.mood {
        Mood::Paused => Some((palette.paused, 0.32)),
        Mood::Error => Some((palette.error, 0.15 + 0.4 * (-age * 1.5).exp())),
        _ => None,
    };
    let signal = match pose.mood {
        Mood::Thinking | Mood::Working => 1.0,
        Mood::Listening => 0.6,
        Mood::Paused => 0.15,
        _ => 0.35 + 0.15 * (time * 1.3).sin(),
    };
    Motion {
        center: BODY_CENTER.offset(shake, -lift - 2.0 * breath + 6.0 * press),
        squash_x: 1.0 - 0.015 * breath + 0.07 * press,
        squash_y: 1.0 + 0.025 * breath - 0.09 * press,
        lift,
        tint,
        signal,
    }
}

fn tinted(color: Color, motion: &Motion) -> Color {
    match motion.tint {
        Some((tint, amount)) => color.mix(tint.with_alpha(color.a), amount),
        None => color,
    }
}

fn ground_shadow(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let shrink = 1.0 - motion.lift * 0.012;
    let center = Point::new(motion.center.x, 214.0);
    shapes.push(Shape::Fill {
        outline: ellipse(center, 50.0 * shrink, 9.0 * shrink, 0.0, ELLIPSE_SEGMENTS),
        paint: Paint::Radial {
            center,
            radius: 50.0 * shrink,
            stops: vec![
                GradientStop::new(0.0, palette.ground.faded(shrink)),
                GradientStop::new(1.0, palette.ground.with_alpha(0.0)),
            ],
        },
    });
}

fn rings(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    match pose.mood {
        Mood::Listening => {
            for phase in [0.0, 0.5] {
                let t = (pose.time * 0.9 + phase).fract();
                let radius = BODY_RADIUS + 8.0 + 34.0 * t;
                shapes.push(Shape::Stroke {
                    points: ellipse(motion.center, radius, radius, 0.0, ELLIPSE_SEGMENTS),
                    width: 3.0 * (1.0 - t) + 0.5,
                    color: palette.ring.faded((1.0 - t) * 0.8),
                    closed: true,
                });
            }
        }
        Mood::Paused => {
            let radius = BODY_RADIUS + 10.0;
            shapes.push(Shape::Stroke {
                points: ellipse(motion.center, radius, radius, 0.0, ELLIPSE_SEGMENTS),
                width: 3.0,
                color: palette.paused.faded(0.75),
                closed: true,
            });
        }
        _ => {}
    }
}

/// Points of the signal tail, from where it leaves the body to its terminal.
fn tail_points(pose: &Pose, motion: &Motion) -> Vec<Point> {
    let center = motion.center;
    let sway = (pose.time * 1.1).sin() * 6.0;
    let start = center.offset(
        BODY_RADIUS * 0.55 * motion.squash_x,
        BODY_RADIUS * 0.6 * motion.squash_y,
    );
    let end = center.offset(84.0 + sway * 0.4, 52.0 - sway);
    let control_a = start.offset(26.0, 34.0);
    let control_b = end.offset(-38.0, 22.0 + sway);
    let mut points = vec![start];
    points.extend(cubic(start, control_a, control_b, end, CURVE_STEPS));
    points
}

fn tail(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    let points = tail_points(pose, motion);
    let Some(&terminal) = points.last() else {
        return;
    };
    shapes.push(Shape::Stroke {
        points: points.clone(),
        width: 10.0,
        color: tinted(palette.limb, motion),
        closed: false,
    });
    shapes.push(Shape::Stroke {
        points: points
            .iter()
            .map(|point| point.offset(-1.5, -2.0))
            .collect(),
        width: 3.0,
        color: tinted(palette.limb_light, motion).faded(0.8),
        closed: false,
    });
    let pulse = 0.5 + 0.5 * (pose.time * 4.0).sin();
    let glow = motion.signal * (0.55 + 0.45 * pulse);
    glow_dot(shapes, terminal, 11.0, 26.0 + 6.0 * glow, glow, palette);
    if matches!(pose.mood, Mood::Thinking | Mood::Working) {
        let progress = (pose.time * 1.25).fract();
        let index = ((points.len() - 1) as f32 * progress) as usize;
        glow_dot(shapes, points[index], 5.0, 14.0, 1.0, palette);
    }
}

fn glow_dot(
    shapes: &mut Vec<Shape>,
    center: Point,
    radius: f32,
    halo: f32,
    strength: f32,
    palette: &Palette,
) {
    shapes.push(Shape::Fill {
        outline: ellipse(center, halo, halo, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center,
            radius: halo,
            stops: vec![
                GradientStop::new(0.0, palette.spark.faded(0.7 * strength)),
                GradientStop::new(1.0, palette.spark.with_alpha(0.0)),
            ],
        },
    });
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: center.offset(-radius * 0.3, -radius * 0.35),
            radius: radius * 1.3,
            stops: vec![
                GradientStop::new(0.0, palette.spark_core),
                GradientStop::new(1.0, palette.spark),
            ],
        },
    });
}

fn dendrites(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    let (spread, reach) = match pose.mood {
        Mood::Listening => (0.75, 1.12),
        Mood::Paused => (1.25, 0.9),
        _ => (1.0, 1.0),
    };
    for (side, phase) in [(-1.0_f32, 0.0_f32), (1.0, 1.9)] {
        let sway = 0.09 * (pose.time * 1.7 + phase).sin();
        let base_angle = -PI / 2.0 + side * 0.55 * spread;
        let base = Point::new(
            motion.center.x + BODY_RADIUS * 0.8 * base_angle.cos() * motion.squash_x,
            motion.center.y + BODY_RADIUS * 0.8 * base_angle.sin() * motion.squash_y,
        );
        let tip = base
            .offset(side * 26.0 * spread, -46.0 * reach)
            .rotated(base, side * sway);
        let control_a = base
            .offset(side * 2.0, -24.0 * reach)
            .rotated(base, side * sway * 0.5);
        let control_b = tip.offset(-side * 14.0, 10.0);
        let mut stem = vec![base];
        stem.extend(cubic(base, control_a, control_b, tip, CURVE_STEPS));
        let fork = stem[stem.len() / 2];
        let twig_tip = fork
            .offset(side * 20.0 * spread, -6.0)
            .rotated(fork, side * sway * 1.6);
        let limb = tinted(palette.limb, motion);
        shapes.push(Shape::Stroke {
            points: stem,
            width: 8.0,
            color: limb,
            closed: false,
        });
        shapes.push(Shape::Stroke {
            points: vec![fork, twig_tip],
            width: 5.0,
            color: limb,
            closed: false,
        });
        bulb(shapes, tip, 8.0, palette, motion);
        bulb(shapes, twig_tip, 5.0, palette, motion);
    }
}

fn bulb(shapes: &mut Vec<Shape>, center: Point, radius: f32, palette: &Palette, motion: &Motion) {
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: center.offset(-radius * 0.35, -radius * 0.4),
            radius: radius * 1.4,
            stops: vec![
                GradientStop::new(0.0, tinted(palette.limb_light, motion)),
                GradientStop::new(1.0, tinted(palette.limb, motion)),
            ],
        },
    });
}

fn body(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let center = motion.center;
    let outline = ellipse(
        center,
        BODY_RADIUS * motion.squash_x,
        BODY_RADIUS * motion.squash_y,
        0.0,
        ELLIPSE_SEGMENTS,
    );
    shapes.push(Shape::Fill {
        outline,
        paint: Paint::Radial {
            center: center.offset(-20.0, -24.0),
            radius: BODY_RADIUS * 1.55,
            stops: vec![
                GradientStop::new(0.0, tinted(palette.body_light, motion)),
                GradientStop::new(0.42, tinted(palette.body, motion)),
                GradientStop::new(1.0, tinted(palette.body_dark, motion)),
            ],
        },
    });
    let gloss = center.offset(-22.0, -30.0);
    shapes.push(Shape::Fill {
        outline: ellipse(gloss, 20.0, 11.0, -0.55, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: gloss,
            radius: 20.0,
            stops: vec![
                GradientStop::new(0.0, palette.highlight),
                GradientStop::new(1.0, palette.highlight.with_alpha(0.0)),
            ],
        },
    });
    shapes.push(Shape::Fill {
        outline: ellipse(center.offset(-40.0, -6.0), 3.5, 3.5, 0.0, 12),
        paint: Paint::Solid(palette.highlight.faded(0.8)),
    });
}

fn blink_openness(time: f32) -> f32 {
    let phase = time.rem_euclid(BLINK_PERIOD);
    if phase < BLINK_LENGTH {
        (1.0 - (phase / BLINK_LENGTH * PI).sin()).max(0.08)
    } else {
        1.0
    }
}

fn face(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    let center = motion.center;
    let look = match pose.mood {
        Mood::Thinking => Point::new(0.7, -0.8),
        _ => Point::new(pose.look.x.clamp(-1.0, 1.0), pose.look.y.clamp(-1.0, 1.0)),
    };
    let openness = match pose.mood {
        Mood::Paused => 0.4,
        Mood::Error => 0.55,
        _ => blink_openness(pose.time),
    };
    for side in [-1.0_f32, 1.0] {
        shapes.push(Shape::Fill {
            outline: ellipse(
                center.offset(side * 33.0, 16.0),
                9.0,
                5.0,
                0.0,
                SMALL_SEGMENTS,
            ),
            paint: Paint::Solid(palette.cheek),
        });
        let eye = center.offset(side * 19.0 + look.x * 5.0, -4.0 + look.y * 4.0);
        if pose.mood == Mood::Done {
            let arc = (0..=12)
                .map(|step| {
                    let angle = PI + PI * step as f32 / 12.0;
                    Point::new(eye.x + 8.0 * angle.cos(), eye.y + 3.0 + 7.0 * angle.sin())
                })
                .collect();
            shapes.push(Shape::Stroke {
                points: arc,
                width: 4.0,
                color: palette.eye,
                closed: false,
            });
            continue;
        }
        let height = (10.5 * openness).max(1.4);
        shapes.push(Shape::Fill {
            outline: ellipse(eye, 7.0, height, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        });
        if openness > 0.5 {
            shapes.push(Shape::Fill {
                outline: ellipse(eye.offset(-2.2, -3.8), 2.6, 2.6, 0.0, 12),
                paint: Paint::Solid(palette.eye_shine),
            });
        }
    }
    mouth(shapes, pose, center, palette);
}

fn mouth(shapes: &mut Vec<Shape>, pose: &Pose, center: Point, palette: &Palette) {
    let anchor = center.offset(0.0, 15.0);
    match pose.mood {
        Mood::Listening => shapes.push(Shape::Fill {
            outline: ellipse(anchor.offset(0.0, 1.0), 4.0, 5.0, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        }),
        Mood::Error => {
            let wobble = (pose.time * 9.0).sin() * 1.5;
            let left = anchor.offset(-7.0, 3.0);
            let right = anchor.offset(7.0, 3.0);
            let mut points = vec![left];
            points.extend(cubic(
                left,
                left.offset(4.0, -4.0 + wobble),
                right.offset(-4.0, -4.0 - wobble),
                right,
                10,
            ));
            shapes.push(Shape::Stroke {
                points,
                width: 3.0,
                color: palette.eye,
                closed: false,
            });
        }
        _ => {
            let width = if pose.mood == Mood::Done { 10.0 } else { 7.0 };
            let depth = if pose.mood == Mood::Done { 8.0 } else { 5.0 };
            let left = anchor.offset(-width, 0.0);
            let right = anchor.offset(width, 0.0);
            let mut points = vec![left];
            points.extend(cubic(
                left,
                left.offset(width * 0.4, depth),
                right.offset(-width * 0.4, depth),
                right,
                10,
            ));
            shapes.push(Shape::Stroke {
                points,
                width: 3.0,
                color: palette.eye,
                closed: false,
            });
        }
    }
}

fn effects(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    match pose.mood {
        Mood::Thinking => {
            for index in 0..3 {
                let angle = pose.time * 2.2 + index as f32 * TAU / 3.0;
                let point = motion
                    .center
                    .offset(0.0, -18.0)
                    .offset(78.0 * angle.cos(), 30.0 * angle.sin() - 44.0);
                let size = 3.0 + 1.5 * (angle * 2.0).sin().abs();
                glow_dot(shapes, point, size, size * 2.6, 0.8, palette);
            }
        }
        Mood::Done if pose.mood_age < 1.2 => {
            let progress = pose.mood_age / 1.2;
            for index in 0..6 {
                let angle = index as f32 * TAU / 6.0 + 0.3;
                let distance = BODY_RADIUS + 10.0 + 42.0 * progress;
                let point = motion
                    .center
                    .offset(distance * angle.cos(), distance * angle.sin());
                let outline = star(point, 9.0 * (1.0 - progress * 0.6), 3.0);
                shapes.push(Shape::Fill {
                    outline,
                    paint: Paint::Solid(palette.spark.faded(1.0 - progress)),
                });
            }
        }
        _ => {}
    }
}

/// A four-pointed sparkle.
fn star(center: Point, outer: f32, inner: f32) -> Vec<Point> {
    (0..8)
        .map(|index| {
            let angle = index as f32 * PI / 4.0 - PI / 2.0;
            let radius = if index % 2 == 0 { outer } else { inner };
            Point::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        })
        .collect()
}

fn scale_paint(paint: &mut Paint, pivot: Point, factor: f32) {
    match paint {
        Paint::Solid(_) => {}
        Paint::Radial { center, radius, .. } => {
            *center = center.scaled(pivot, factor);
            *radius *= factor;
        }
        Paint::Linear { from, to, .. } => {
            *from = from.scaled(pivot, factor);
            *to = to.scaled(pivot, factor);
        }
    }
}

fn scale_shape(shape: &mut Shape, pivot: Point, factor: f32) {
    match shape {
        Shape::Fill { outline, paint } => {
            outline
                .iter_mut()
                .for_each(|point| *point = point.scaled(pivot, factor));
            scale_paint(paint, pivot, factor);
        }
        Shape::Stroke { points, width, .. } => {
            points
                .iter_mut()
                .for_each(|point| *point = point.scaled(pivot, factor));
            *width *= factor;
        }
    }
}

/// Smallest box holding every point, used by tests and the brand tool.
pub fn bounds(shapes: &[Shape]) -> (Point, Point) {
    let mut min = Point::new(f32::MAX, f32::MAX);
    let mut max = Point::new(f32::MIN, f32::MIN);
    for shape in shapes {
        let (points, pad) = match shape {
            Shape::Fill { outline, .. } => (outline, 0.0),
            Shape::Stroke { points, width, .. } => (points, width / 2.0),
        };
        for point in points {
            min = Point::new(min.x.min(point.x - pad), min.y.min(point.y - pad));
            max = Point::new(max.x.max(point.x + pad), max.y.max(point.y + pad));
        }
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::centroid;

    const ALL: [Mood; 7] = [
        Mood::Idle,
        Mood::Listening,
        Mood::Thinking,
        Mood::Working,
        Mood::Paused,
        Mood::Error,
        Mood::Done,
    ];

    fn palette() -> Palette {
        let color = Color::new(0.5, 0.5, 0.5, 1.0);
        Palette {
            body_light: color,
            body: color,
            body_dark: color,
            limb: color,
            limb_light: color,
            spark: color,
            spark_core: color,
            eye: color,
            eye_shine: color,
            cheek: color,
            highlight: color,
            ground: color,
            paused: color,
            error: color,
            ring: color,
        }
    }

    #[test]
    fn every_mood_stays_inside_the_design_square() {
        for mood in ALL {
            for step in 0..120 {
                let time = step as f32 * 0.05;
                let pose = Pose {
                    mood,
                    time,
                    mood_age: time,
                    look: Point::new(1.0, -1.0),
                    hover: 1.0,
                    press: 1.0,
                };
                let (min, max) = bounds(&draw(&pose, &palette()));
                assert!(
                    min.x >= 0.0 && min.y >= 0.0,
                    "{mood:?} at {time} leaves the square: {min:?}"
                );
                assert!(
                    max.x <= DESIGN_SIZE && max.y <= DESIGN_SIZE,
                    "{mood:?} at {time} leaves the square: {max:?}"
                );
            }
        }
    }

    #[test]
    fn fills_are_fan_safe_and_finite() {
        for mood in ALL {
            for shape in draw(&Pose::still(mood), &palette()) {
                if let Shape::Fill { outline, .. } = &shape {
                    assert!(outline.len() >= 3);
                    let middle = centroid(outline);
                    assert!(middle.x.is_finite() && middle.y.is_finite());
                }
            }
        }
    }

    #[test]
    fn blink_is_brief() {
        assert!(blink_openness(BLINK_LENGTH / 2.0) < 0.2);
        assert_eq!(blink_openness(BLINK_LENGTH + 0.5), 1.0);
    }
}
