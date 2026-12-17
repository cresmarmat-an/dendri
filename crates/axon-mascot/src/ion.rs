use std::f32::consts::{PI, TAU};

use crate::geometry::{cubic, ellipse, Color, GradientStop, Paint, Point, Shape};

/// Side of the square the mascot is designed in. Renderers scale from here.
pub const DESIGN_SIZE: f32 = 256.0;

const BODY_CENTER: Point = Point::new(128.0, 150.0);
const BODY_RADIUS: f32 = 60.0;
const ELLIPSE_SEGMENTS: usize = 64;
const SMALL_SEGMENTS: usize = 24;
const CURVE_STEPS: usize = 16;
const BLINK_PERIOD: f32 = 4.3;
const BLINK_LENGTH: f32 = 0.16;
// The two small bubbles circle Ion on this flattened orbit.
const ORBIT_X: f32 = 86.0;
const ORBIT_Y: f32 = 16.0;
const ORBIT_DROP: f32 = 28.0;
const BUBBLE_RADIUS: f32 = 12.5;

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
    /// 0..=1, how far Ion has tucked into the screen edge to rest.
    pub tuck: f32,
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
            tuck: 0.0,
        }
    }
}

/// Colors for each part, normally taken from the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub body_light: Color,
    pub body: Color,
    pub body_dark: Color,
    pub rim: Color,
    pub sheen_warm: Color,
    pub sheen_cool: Color,
    pub limb: Color,
    pub limb_light: Color,
    pub spark: Color,
    pub spark_core: Color,
    pub eye: Color,
    pub eye_shine: Color,
    pub highlight: Color,
    pub ground: Color,
    pub paused: Color,
    pub error: Color,
    pub ring: Color,
}

/// Motion values derived once per frame from the pose.
#[derive(Debug, Clone, Copy)]
struct Motion {
    center: Point,
    squash_x: f32,
    squash_y: f32,
    lift: f32,
    tint: Option<(Color, f32)>,
    /// 0..=1, how brightly the antenna tips glow.
    signal: f32,
    /// Orbit angle of the first bubble; the second sits opposite.
    orbit: f32,
    /// Orbit size, 1 is the resting orbit.
    orbit_scale: f32,
    /// Antenna spread and length, 1 is the resting shape.
    spread: f32,
    reach: f32,
}

/// Draws Ion for one frame, back to front, in `DESIGN_SIZE` units.
pub fn draw(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    let motion = motion(pose, palette);
    let mut shapes = Vec::with_capacity(96);
    ground_shadow(&mut shapes, &motion, palette);
    rings(&mut shapes, pose, &motion, palette);
    bubbles(&mut shapes, pose, &motion, palette, Layer::Behind);
    antennae(&mut shapes, pose, &motion, palette);
    body(&mut shapes, &motion, palette);
    face(&mut shapes, pose, &motion, palette);
    bubbles(&mut shapes, pose, &motion, palette, Layer::Front);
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
    let tuck = pose.tuck.clamp(0.0, 1.0);
    let hover = pose.hover.clamp(0.0, 1.0);
    let press = pose.press.clamp(0.0, 1.0);
    let breath_speed = match pose.mood {
        Mood::Working => 2.4,
        Mood::Listening | Mood::Thinking => 1.4,
        Mood::Paused => 0.6,
        _ => 1.0 - 0.4 * tuck,
    };
    let breath = (time * TAU / 3.2 * breath_speed).sin();
    let mut lift = 4.0 * hover;
    let mut shake = 0.0;
    match pose.mood {
        Mood::Working => lift += 5.0 * (time * 6.0).sin().abs(),
        Mood::Done if age < 0.7 => lift += 18.0 * (age / 0.7 * PI).sin(),
        Mood::Error => shake = 7.0 * (age * 42.0).sin() * (-age * 4.0).exp(),
        _ => {}
    }
    // Resting in the edge, Ion sways slowly instead of bobbing.
    let sway = tuck * 3.0 * (time * 0.8).sin();
    let tint = match pose.mood {
        Mood::Paused => Some((palette.paused, 0.32)),
        Mood::Error => Some((palette.error, 0.15 + 0.4 * (-age * 1.5).exp())),
        _ => None,
    };
    let signal = match pose.mood {
        Mood::Thinking | Mood::Working => 1.0,
        Mood::Listening => 0.85,
        Mood::Paused => 0.2,
        _ => 0.55 + 0.15 * (time * 1.3).sin() + 0.3 * hover - 0.3 * tuck,
    };
    let orbit_speed = match pose.mood {
        Mood::Thinking => 1.6,
        Mood::Working => 2.4,
        Mood::Paused => 0.0,
        Mood::Listening => 0.7,
        _ => 0.35 - 0.2 * tuck,
    };
    let orbit_rest = match pose.mood {
        Mood::Listening => 0.9,
        _ => 1.0,
    };
    let (spread, reach) = match pose.mood {
        Mood::Listening => (0.8, 1.12),
        Mood::Paused => (1.2, 0.9),
        _ => (1.0 + 0.15 * tuck, 1.0 + 0.08 * hover - 0.12 * tuck),
    };
    Motion {
        center: BODY_CENTER.offset(shake + sway, -lift - 2.0 * breath + 6.0 * press),
        squash_x: 1.0 - 0.015 * breath + 0.07 * press,
        squash_y: 1.0 + 0.025 * breath - 0.09 * press,
        lift,
        tint,
        signal: signal.clamp(0.0, 1.0),
        orbit: time * orbit_speed,
        orbit_scale: orbit_rest - 0.14 * press - 0.16 * tuck,
        spread,
        reach,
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
    let center = Point::new(motion.center.x, 224.0);
    shapes.push(Shape::Fill {
        outline: ellipse(center, 50.0 * shrink, 7.0 * shrink, 0.0, ELLIPSE_SEGMENTS),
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
                let radius = BODY_RADIUS + 8.0 + 28.0 * t;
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

/// Which side of the body a bubble is drawn on, so it can pass behind Ion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Behind,
    Front,
}

fn bubbles(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette, layer: Layer) {
    let center = motion.center.offset(0.0, ORBIT_DROP);
    for index in 0..2 {
        let angle = motion.orbit + index as f32 * PI;
        // Depth runs from -1 (behind Ion) to 1 (in front of Ion).
        let depth = angle.sin();
        let in_front = depth >= 0.0;
        if in_front != (layer == Layer::Front) {
            continue;
        }
        let bob = 3.0 * (pose.time * 1.6 + index as f32 * 2.1).sin();
        let position = Point::new(
            center.x + ORBIT_X * motion.orbit_scale * angle.cos(),
            center.y + ORBIT_Y * motion.orbit_scale * depth + bob,
        );
        let radius = BUBBLE_RADIUS * (0.88 + 0.12 * depth);
        let fade = 0.75 + 0.25 * (depth + 1.0) / 2.0;
        glass_bead(shapes, position, radius, fade, palette, motion);
    }
}

/// A small glass bead, the same material as Ion's body.
fn glass_bead(
    shapes: &mut Vec<Shape>,
    center: Point,
    radius: f32,
    fade: f32,
    palette: &Palette,
    motion: &Motion,
) {
    halo(shapes, center, radius * 1.6, palette.sheen_cool, 0.4 * fade);
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: center.offset(-radius * 0.35, -radius * 0.4),
            radius: radius * 1.5,
            stops: vec![
                GradientStop::new(0.0, tinted(palette.body_light, motion).faded(fade)),
                GradientStop::new(0.55, tinted(palette.body, motion).faded(fade)),
                GradientStop::new(1.0, tinted(palette.sheen_cool, motion).faded(fade)),
            ],
        },
    });
    shapes.push(Shape::Stroke {
        points: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        width: 2.0,
        color: tinted(palette.rim, motion).faded(fade),
        closed: true,
    });
    shapes.push(Shape::Fill {
        outline: ellipse(
            center.offset(-radius * 0.35, -radius * 0.38),
            radius * 0.32,
            radius * 0.22,
            -0.6,
            12,
        ),
        paint: Paint::Solid(palette.highlight.faded(fade)),
    });
}

/// A soft round glow that fades to nothing at `radius`.
fn halo(shapes: &mut Vec<Shape>, center: Point, radius: f32, color: Color, strength: f32) {
    if strength <= 0.01 {
        return;
    }
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center,
            radius,
            stops: vec![
                GradientStop::new(0.0, color.faded(strength.min(1.0))),
                GradientStop::new(1.0, color.with_alpha(0.0)),
            ],
        },
    });
}

/// One branch of an antenna: its points from root to tip.
struct Branch {
    points: Vec<Point>,
    width: f32,
    tip_radius: f32,
    warm: bool,
}

/**
    Each antenna is a dendrite: a stem out of the top of the bubble that forks
    into three glowing tips. The tips alternate cyan and lavender, as in the
    concept art.
*/
fn antenna_branches(pose: &Pose, motion: &Motion, side: f32) -> Vec<Branch> {
    let phase = if side < 0.0 { 0.0 } else { 1.9 };
    let sway = 0.08 * (pose.time * 1.7 + phase).sin();
    let base_angle = -PI / 2.0 + side * 0.62 * motion.spread;
    let root = Point::new(
        motion.center.x + BODY_RADIUS * 0.86 * base_angle.cos() * motion.squash_x,
        motion.center.y + BODY_RADIUS * 0.86 * base_angle.sin() * motion.squash_y,
    );
    let reach = motion.reach;
    let fork = root
        .offset(side * 9.0 * motion.spread, -20.0 * reach)
        .rotated(root, side * sway);
    let mut stem = vec![root];
    stem.extend(cubic(
        root,
        root.offset(side * 2.0, -8.0 * reach),
        fork.offset(-side * 4.0, 6.0),
        fork,
        CURVE_STEPS,
    ));
    let twig = |dx: f32, dy: f32, bend: f32, wobble: f32| {
        let tip = fork
            .offset(side * dx * motion.spread, -dy * reach)
            .rotated(fork, side * sway * wobble);
        let control = fork
            .offset(side * dx * 0.2 * motion.spread, -dy * 0.6 * reach)
            .offset(-side * bend, 0.0);
        let mut points = vec![fork];
        points.extend(cubic(fork, control, control, tip, CURVE_STEPS));
        points
    };
    vec![
        Branch {
            points: stem,
            width: 7.5,
            tip_radius: 0.0,
            warm: false,
        },
        Branch {
            points: twig(23.0, 5.0, -4.0, 1.6),
            width: 5.0,
            tip_radius: 6.0,
            warm: false,
        },
        Branch {
            points: twig(15.0, 20.0, 3.0, 1.2),
            width: 5.5,
            tip_radius: 7.0,
            warm: true,
        },
        Branch {
            points: twig(-1.0, 26.0, 4.0, 0.8),
            width: 5.0,
            tip_radius: 6.0,
            warm: false,
        },
    ]
}

fn antennae(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    let limb = tinted(palette.limb, motion);
    let limb_light = tinted(palette.limb_light, motion);
    let rim = tinted(palette.rim, motion);
    let mut tips = Vec::with_capacity(6);
    for side in [-1.0_f32, 1.0] {
        let branches = antenna_branches(pose, motion, side);
        // A darker casing under every branch keeps the thin glass visible on light desktops.
        for branch in &branches {
            shapes.push(Shape::Stroke {
                points: branch.points.clone(),
                width: branch.width + 2.5,
                color: rim.faded(0.75),
                closed: false,
            });
        }
        for branch in &branches {
            shapes.push(Shape::Stroke {
                points: branch.points.clone(),
                width: branch.width,
                color: limb,
                closed: false,
            });
            shapes.push(Shape::Stroke {
                points: branch
                    .points
                    .iter()
                    .map(|point| point.offset(-0.8, -0.8))
                    .collect(),
                width: branch.width * 0.35,
                color: limb_light.faded(0.9),
                closed: false,
            });
        }
        if pose.mood == Mood::Working {
            // A pulse climbs each stem while Ion acts.
            let stem = &branches[0].points;
            let progress = (pose.time * 1.4 + side * 0.25).rem_euclid(1.0);
            let index = ((stem.len() - 1) as f32 * progress) as usize;
            halo(shapes, stem[index], 8.0, palette.spark, 0.9);
        }
        for (order, branch) in branches.iter().enumerate() {
            if branch.tip_radius <= 0.0 {
                continue;
            }
            if let Some(&tip) = branch.points.last() {
                tips.push((tip, branch.tip_radius, branch.warm, order as f32 + side));
            }
        }
    }
    for (tip, radius, warm, order) in tips {
        let pulse = match pose.mood {
            // Tips light up one after another while Ion thinks.
            Mood::Thinking => 0.5 + 0.5 * (pose.time * 5.0 - order * 0.9).sin(),
            _ => 0.8 + 0.2 * (pose.time * 2.2 + order).sin(),
        };
        let glow = if warm {
            palette.sheen_warm
        } else {
            palette.spark
        };
        spark(shapes, tip, radius, motion.signal * pulse, glow, palette);
    }
}

fn spark(
    shapes: &mut Vec<Shape>,
    center: Point,
    radius: f32,
    strength: f32,
    glow: Color,
    palette: &Palette,
) {
    halo(shapes, center, radius * 2.6, glow, 0.8 * strength);
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: center.offset(-radius * 0.3, -radius * 0.35),
            radius: radius * 1.3,
            stops: vec![
                GradientStop::new(0.0, palette.spark_core),
                GradientStop::new(1.0, glow.mix(palette.spark_core, 0.25)),
            ],
        },
    });
    shapes.push(Shape::Stroke {
        points: ellipse(center, radius, radius, 0.0, SMALL_SEGMENTS),
        width: 1.5,
        color: palette.rim.faded(0.6),
        closed: true,
    });
}

fn body(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let center = motion.center;
    let radius_x = BODY_RADIUS * motion.squash_x;
    let radius_y = BODY_RADIUS * motion.squash_y;
    // A cool aura so the pale glass still separates from dark desktops.
    halo(
        shapes,
        center,
        BODY_RADIUS + 18.0,
        palette.sheen_cool,
        0.3 + 0.25 * motion.signal,
    );
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius_x, radius_y, 0.0, ELLIPSE_SEGMENTS),
        paint: Paint::Radial {
            center: center.offset(-15.0, -19.0),
            radius: BODY_RADIUS * 1.6,
            stops: vec![
                GradientStop::new(0.0, tinted(palette.body_light, motion)),
                GradientStop::new(0.5, tinted(palette.body, motion)),
                GradientStop::new(1.0, tinted(palette.body_dark, motion)),
            ],
        },
    });
    // Iridescence: a lavender bloom low on the left, a cyan one on the right.
    sheen(
        shapes,
        center.offset(-22.0, 28.0),
        (32.0, 22.0, 0.4),
        palette.sheen_warm,
        0.55,
    );
    sheen(
        shapes,
        center.offset(34.0, 9.0),
        (19.0, 36.0, -0.15),
        palette.sheen_cool,
        0.5,
    );
    // The glass edge: a darker outer line and a thin light line just inside it.
    shapes.push(Shape::Stroke {
        points: ellipse(center, radius_x, radius_y, 0.0, ELLIPSE_SEGMENTS),
        width: 3.5,
        color: tinted(palette.rim, motion),
        closed: true,
    });
    shapes.push(Shape::Stroke {
        points: ellipse(
            center,
            radius_x - 4.5,
            radius_y - 4.5,
            0.0,
            ELLIPSE_SEGMENTS,
        ),
        width: 1.6,
        color: palette.highlight.faded(0.55),
        closed: true,
    });
    let gloss = center.offset(-22.0, -30.0);
    shapes.push(Shape::Fill {
        outline: ellipse(gloss, 21.0, 10.0, -0.6, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: gloss,
            radius: 21.0,
            stops: vec![
                GradientStop::new(0.0, palette.highlight),
                GradientStop::new(1.0, palette.highlight.with_alpha(0.0)),
            ],
        },
    });
    shapes.push(Shape::Fill {
        outline: ellipse(center.offset(-41.0, -7.0), 3.3, 3.3, 0.0, 12),
        paint: Paint::Solid(palette.highlight.faded(0.85)),
    });
    let bounce = center.offset(21.0, 43.0);
    shapes.push(Shape::Fill {
        outline: ellipse(bounce, 15.0, 4.5, -0.35, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: bounce,
            radius: 15.0,
            stops: vec![
                GradientStop::new(0.0, palette.highlight.faded(0.45)),
                GradientStop::new(1.0, palette.highlight.with_alpha(0.0)),
            ],
        },
    });
}

/// A soft colored bloom inside the glass. `size` is radius x, radius y and rotation.
fn sheen(
    shapes: &mut Vec<Shape>,
    center: Point,
    size: (f32, f32, f32),
    color: Color,
    strength: f32,
) {
    let (radius_x, radius_y, rotation) = size;
    shapes.push(Shape::Fill {
        outline: ellipse(center, radius_x, radius_y, rotation, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center,
            radius: radius_x.max(radius_y),
            stops: vec![
                GradientStop::new(0.0, color.faded(strength)),
                GradientStop::new(1.0, color.with_alpha(0.0)),
            ],
        },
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
    // Tucked into the edge, Ion dozes with half-closed eyes.
    let drowsy = 1.0 - 0.5 * pose.tuck.clamp(0.0, 1.0);
    let openness = match pose.mood {
        Mood::Paused => 0.4,
        Mood::Error => 0.55,
        _ => blink_openness(pose.time) * drowsy,
    };
    for side in [-1.0_f32, 1.0] {
        let eye = center.offset(side * 21.0 + look.x * 5.0, -2.0 + look.y * 4.0);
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
        let height = (10.0 * openness).max(1.4);
        shapes.push(Shape::Fill {
            outline: ellipse(eye, 8.5, height, 0.0, SMALL_SEGMENTS),
            paint: Paint::Radial {
                center: eye.offset(0.0, height * 0.5),
                radius: 10.5,
                stops: vec![
                    GradientStop::new(0.0, palette.eye.mix(palette.ring, 0.3)),
                    GradientStop::new(1.0, palette.eye),
                ],
            },
        });
        if openness > 0.5 {
            shapes.push(Shape::Fill {
                outline: ellipse(eye.offset(-2.6, -3.8), 2.9, 2.9, 0.0, 12),
                paint: Paint::Solid(palette.eye_shine),
            });
            shapes.push(Shape::Fill {
                outline: ellipse(eye.offset(2.8, 3.3), 1.3, 1.3, 0.0, 8),
                paint: Paint::Solid(palette.eye_shine.faded(0.7)),
            });
        }
    }
    mouth(shapes, pose, center, palette);
}

fn mouth(shapes: &mut Vec<Shape>, pose: &Pose, center: Point, palette: &Palette) {
    let anchor = center.offset(0.0, 15.0);
    if pose.mood == Mood::Listening {
        shapes.push(Shape::Fill {
            outline: ellipse(anchor.offset(0.0, 1.0), 4.0, 5.0, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        });
        return;
    }
    let (width, depth) = match pose.mood {
        Mood::Done => (10.0, 8.0),
        // A flat, wavering line reads as worried at small sizes.
        Mood::Error => (7.5, -3.0 + 1.5 * (pose.time * 9.0).sin()),
        _ => (8.0, 5.5),
    };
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

fn effects(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    if pose.mood != Mood::Done || pose.mood_age >= 1.2 {
        return;
    }
    let progress = pose.mood_age / 1.2;
    for index in 0..6 {
        let angle = index as f32 * TAU / 6.0 + 0.3;
        let distance = BODY_RADIUS + 8.0 + 30.0 * progress;
        let point = motion
            .center
            .offset(distance * angle.cos(), distance * angle.sin());
        let color = if index % 2 == 0 {
            palette.spark
        } else {
            palette.sheen_warm
        };
        shapes.push(Shape::Fill {
            outline: star(point, 9.0 * (1.0 - progress * 0.6), 3.0),
            paint: Paint::Solid(color.faded(1.0 - progress)),
        });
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
            rim: color,
            sheen_warm: color,
            sheen_cool: color,
            limb: color,
            limb_light: color,
            spark: color,
            spark_core: color,
            eye: color,
            eye_shine: color,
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
            for tuck in [0.0, 1.0] {
                for step in 0..160 {
                    let time = step as f32 * 0.05;
                    let pose = Pose {
                        mood,
                        time,
                        mood_age: time,
                        look: Point::new(1.0, -1.0),
                        hover: 1.0,
                        press: 1.0,
                        tuck,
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

    #[test]
    fn bubbles_pass_behind_and_in_front() {
        let pose = Pose::still(Mood::Idle);
        let rest = motion(&pose, &palette());
        let count = |orbit: f32, layer: Layer| {
            let turned = Motion { orbit, ..rest };
            let mut shapes = Vec::new();
            bubbles(&mut shapes, &pose, &turned, &palette(), layer);
            shapes.len()
        };
        // A quarter turn puts one bubble in front of Ion and the other behind.
        assert!(count(PI / 2.0, Layer::Front) > 0);
        assert!(count(PI / 2.0, Layer::Behind) > 0);
    }

    #[test]
    fn tucked_ion_looks_drowsy() {
        let awake = Pose::still(Mood::Idle);
        let resting = Pose { tuck: 1.0, ..awake };
        let eye_height = |pose: &Pose| {
            let mut shapes = Vec::new();
            face(&mut shapes, pose, &motion(pose, &palette()), &palette());
            let (min, max) = bounds(&shapes[..1]);
            max.y - min.y
        };
        assert!(eye_height(&resting) < eye_height(&awake));
    }
}
