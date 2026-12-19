use std::f32::consts::{PI, TAU};

use crate::geometry::{cubic, ellipse, Color, GradientStop, Paint, Point, Shape};

/// Side of the square the mascot is designed in. Renderers scale from here.
pub const DESIGN_SIZE: f32 = 256.0;

const BODY_CENTER: Point = Point::new(128.0, 160.0);
const BODY_RADIUS_X: f32 = 62.0;
const BODY_RADIUS_Y: f32 = 57.0;
// How much wider the body is at the bottom than at the top, like a soft gumdrop pear.
const BODY_FLARE: f32 = 0.08;
const ELLIPSE_SEGMENTS: usize = 64;
const SMALL_SEGMENTS: usize = 28;
const CURVE_STEPS: usize = 20;
const BLINK_PERIOD: f32 = 4.3;
const BLINK_LENGTH: f32 = 0.16;
// Dendri waves on its own now and then, so the idle dock feels alive.
const WAVE_PERIOD: f32 = 9.0;
const WAVE_LENGTH: f32 = 1.4;
const ARM_REST: f32 = 0.42;
const ARM_RAISED: f32 = 2.35;
/// How far Dendri leans out of the screen edge to peek, in radians, when fully tucked.
const PEEK_TILT: f32 = 0.38;
/// Dendri leans from the bottom of its body, like ducking out from behind a wall.
const PEEK_PIVOT: Point = Point::new(128.0, 214.0);
/// The small rocking while it peeks, in radians.
const PEEK_ROCK: f32 = 0.035;
/// Mouth openings per second while talking, roughly a relaxed speaking pace.
const SYLLABLE_RATE: f32 = 5.2;
/// Talking nods follow phrases, which are slower than syllables.
const PHRASE_RATE: f32 = 1.3;

/// What Dendri is doing, which drives every animation.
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
    /// 0..=1, how far Dendri has tucked into the screen edge.
    pub tuck: f32,
    /** Which screen edge Dendri tucks into: -1 left, 1 right, 0 none. A tucked Dendri
    leans out from that edge toward the middle of the screen to peek. */
    pub edge: f32,
    /** 0..=1, how much Dendri is talking. The app eases it in when speech starts
    and out when it ends or is cut off, so the mouth settles instead of snapping. */
    pub talk: f32,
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
            edge: 0.0,
            talk: 0.0,
        }
    }
}

/// Colors for each part, normally taken from the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub body_light: Color,
    pub body: Color,
    pub body_dark: Color,
    /// Soft contour and contact shadow, keeps the silhouette at small sizes.
    pub rim: Color,
    /// Bounce light along the shaded edge of the vinyl.
    pub rim_light: Color,
    pub blush: Color,
    /// Arms, feet and the antenna stalk.
    pub limb: Color,
    pub limb_light: Color,
    /// The glowing bead at the antenna tip, the dendri terminal.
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
    /// 0..=1, how brightly the bead glows.
    signal: f32,
    /// Arm angles away from hanging straight down, in radians.
    arm_left: f32,
    arm_right: f32,
    /// Antenna length (1 at rest) and lean (radians, positive leans right).
    reach: f32,
    lean: f32,
    /// Whole-body lean out of the screen edge, clockwise in radians.
    peek: f32,
    /// 0..=1, how far the mouth is open while talking.
    speech: f32,
}

/// Draws Dendri for one frame, back to front, in `DESIGN_SIZE` units.
pub fn draw(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    draw_parts(pose, palette, true)
}

/** How tall Dendri's pointer is from the antenna bead to the feet, in design
units, so the app can scale it to a size in points. */
pub const POINTER_UNITS: f32 = 180.0;

/** Dendri as its own pointer: the whole mascot in the air, without its ground
shadow, moved so the center of its antenna bead sits at the origin. The bead is
the spot Dendri points at and clicks, so the app places the origin there. */
pub fn draw_pointer(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    let mut shapes = draw_parts(pose, palette, false);
    let motion = motion(pose, palette);
    let bead = placed(pose, &motion, bead_center(&motion));
    shapes
        .iter_mut()
        .for_each(|shape| move_shape(shape, -bead.x, -bead.y));
    shapes
}

fn draw_parts(pose: &Pose, palette: &Palette, grounded: bool) -> Vec<Shape> {
    let motion = motion(pose, palette);
    let mut shapes = Vec::with_capacity(64);
    if grounded {
        ground_shadow(&mut shapes, &motion, palette);
    }
    let body_start = shapes.len();
    rings(&mut shapes, pose, &motion, palette);
    feet(&mut shapes, &motion, palette);
    arms(&mut shapes, &motion, palette);
    antenna(&mut shapes, pose, &motion, palette);
    body(&mut shapes, &motion, palette);
    face(&mut shapes, pose, &motion, palette);
    effects(&mut shapes, pose, &motion, palette);
    // The ground shadow stays on the ground; everything above it leans.
    if motion.peek.abs() > f32::EPSILON {
        shapes[body_start..]
            .iter_mut()
            .for_each(|shape| rotate_shape(shape, PEEK_PIVOT, motion.peek));
    }
    let zoom = hover_zoom(pose);
    if (zoom - 1.0).abs() > f32::EPSILON {
        let pivot = Point::new(DESIGN_SIZE / 2.0, DESIGN_SIZE / 2.0);
        shapes
            .iter_mut()
            .for_each(|shape| scale_shape(shape, pivot, zoom));
    }
    shapes
}

fn hover_zoom(pose: &Pose) -> f32 {
    1.0 + 0.045 * pose.hover.clamp(0.0, 1.0)
}

/// Where a point of the upright body lands after the peek lean and hover zoom.
fn placed(pose: &Pose, motion: &Motion, point: Point) -> Point {
    let leaned = point.rotated(PEEK_PIVOT, motion.peek);
    leaned.scaled(
        Point::new(DESIGN_SIZE / 2.0, DESIGN_SIZE / 2.0),
        hover_zoom(pose),
    )
}

/// The antenna's root on the crown and the bead's center, before any lean of the body.
fn antenna_ends(motion: &Motion) -> (Point, Point) {
    let root = motion
        .center
        .offset(0.0, -BODY_RADIUS_Y * motion.squash_y + 5.0);
    let bead = root
        .offset(5.0, -46.0 * motion.reach)
        .rotated(root, motion.lean);
    (root, bead)
}

fn bead_center(motion: &Motion) -> Point {
    antenna_ends(motion).1
}

/// 0..=1, how far into the occasional idle wave Dendri is.
fn idle_wave(time: f32) -> f32 {
    let phase = time.rem_euclid(WAVE_PERIOD);
    if phase < WAVE_LENGTH {
        (phase / WAVE_LENGTH * PI).sin().min(1.0)
    } else {
        0.0
    }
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
    let talk = pose.talk.clamp(0.0, 1.0);
    let speech = talk * syllable(time);
    let phrase = talk * (time * TAU * PHRASE_RATE / 2.0).sin();
    let mut lift = 4.0 * hover + 2.5 * speech;
    let mut shake = 0.0;
    match pose.mood {
        Mood::Working => lift += 4.0 * (time * 6.0).sin().abs(),
        Mood::Done if age < 0.7 => lift += 18.0 * (age / 0.7 * PI).sin(),
        Mood::Error => shake = 7.0 * (age * 42.0).sin() * (-age * 4.0).exp(),
        _ => {}
    }
    // Peeking from the edge, Dendri rocks gently instead of bobbing.
    let edge = pose.edge.clamp(-1.0, 1.0);
    // `rotated` turns clockwise, so a right edge leans the head left, into the screen.
    let peek = -edge * tuck * (PEEK_TILT + PEEK_ROCK * (time * 1.1).sin());
    let tint = match pose.mood {
        Mood::Paused => Some((palette.paused, 0.3)),
        Mood::Error => Some((palette.error, 0.15 + 0.4 * (-age * 1.5).exp())),
        _ => None,
    };
    let signal = match pose.mood {
        Mood::Thinking => 0.6 + 0.4 * (time * 5.0).sin().abs(),
        Mood::Working => 0.75 + 0.25 * (time * 11.0).sin(),
        Mood::Listening => 0.9,
        Mood::Paused => 0.2,
        Mood::Error => 0.3,
        _ => 0.6 + 0.12 * (time * 1.3).sin() + 0.3 * hover - 0.35 * tuck + 0.35 * speech,
    };
    let wave = (hover.max(idle_wave(time)) * (1.0 - tuck)).min(1.0);
    let flap = 0.35 * (time * 9.0).sin();
    let (arm_left, arm_right) = match pose.mood {
        Mood::Done => (ARM_RAISED + flap * 0.5, ARM_RAISED - flap * 0.5),
        Mood::Working => {
            let pump = 0.35 * (time * 8.0).sin();
            (ARM_REST + 0.3 + pump, ARM_REST + 0.3 - pump)
        }
        Mood::Listening => (ARM_REST + 0.25, ARM_REST + 0.25),
        Mood::Error | Mood::Paused => (ARM_REST - 0.2, ARM_REST - 0.2),
        // Talking, Dendri gestures a little with one arm in time with its phrases.
        _ if talk > 0.0 => {
            let resting = ARM_REST - 0.25 * tuck + 0.04 * breath;
            (
                resting + 0.05 * phrase,
                resting + talk * 0.35 + 0.2 * phrase,
            )
        }
        _ => {
            let resting = ARM_REST - 0.25 * tuck + 0.04 * breath;
            let waving = ARM_RAISED + flap;
            (resting, resting + (waving - resting) * wave)
        }
    };
    let (reach, lean) = match pose.mood {
        Mood::Listening => (1.08, -0.1),
        Mood::Error | Mood::Paused => (0.85, 0.55),
        _ => (
            1.0 + 0.05 * hover - 0.06 * tuck + 0.03 * speech,
            // The antenna trails behind the lean, so the peek reads as motion.
            0.08 * (time * 1.5).sin() + 0.25 * edge * tuck + 0.06 * phrase,
        ),
    };
    Motion {
        center: BODY_CENTER.offset(shake, -lift - 1.5 * breath + 6.0 * press),
        squash_x: 1.0 - 0.012 * breath + 0.07 * press,
        squash_y: 1.0 + 0.02 * breath - 0.09 * press,
        lift,
        tint,
        signal: signal.clamp(0.0, 1.0),
        arm_left,
        arm_right,
        reach,
        lean,
        peek: peek + 0.025 * phrase,
        speech,
    }
}

/** 0..=1, how open the mouth is at `time` while talking. Two unrelated rates
keep it from looking like a metronome, and the slow envelope leaves short
closed gaps between words. */
fn syllable(time: f32) -> f32 {
    let syllables = (time * TAU * SYLLABLE_RATE / 2.0).sin().abs();
    let texture = 0.5 + 0.5 * (time * TAU * 3.1).sin();
    let words = (0.5 + 0.5 * (time * TAU * 0.9).sin()).powf(0.6);
    (syllables * (0.55 + 0.45 * texture) * (0.35 + 0.65 * words)).clamp(0.0, 1.0)
}

fn tinted(color: Color, motion: &Motion) -> Color {
    match motion.tint {
        Some((tint, amount)) => color.mix(tint.with_alpha(color.a), amount),
        None => color,
    }
}

/// A soft, wide-bottomed round body outline.
fn gumdrop(center: Point, radius_x: f32, radius_y: f32, flare: f32) -> Vec<Point> {
    (0..ELLIPSE_SEGMENTS)
        .map(|index| {
            let angle = TAU * index as f32 / ELLIPSE_SEGMENTS as f32;
            let (sin, cos) = angle.sin_cos();
            Point::new(
                center.x + radius_x * cos * (1.0 + flare * sin),
                center.y + radius_y * sin,
            )
        })
        .collect()
}

/**
    Matte vinyl: a broad key light from the upper left fading into the base
    color, a darker turn at the far edge, a faint contour for small sizes and a
    bounce light along the shaded side. No hard specular, so it reads as toy
    plastic rather than glass.
*/
fn vinyl(shapes: &mut Vec<Shape>, outline: Vec<Point>, light: Point, size: f32, tones: Tones) {
    shapes.push(Shape::Fill {
        outline: outline.clone(),
        paint: Paint::Radial {
            center: light,
            radius: size,
            stops: vec![
                GradientStop::new(0.0, tones.light),
                GradientStop::new(0.45, tones.base),
                GradientStop::new(1.0, tones.dark),
            ],
        },
    });
    shapes.push(Shape::Stroke {
        points: outline,
        width: tones.contour_width,
        color: tones.contour,
        closed: true,
    });
}

/// The three shades and contour used by `vinyl`.
#[derive(Clone, Copy)]
struct Tones {
    light: Color,
    base: Color,
    dark: Color,
    contour: Color,
    contour_width: f32,
}

fn body_tones(palette: &Palette, motion: &Motion) -> Tones {
    Tones {
        light: tinted(palette.body_light, motion),
        base: tinted(palette.body, motion),
        dark: tinted(palette.body_dark, motion),
        contour: tinted(palette.rim, motion).faded(0.55),
        contour_width: 2.5,
    }
}

fn limb_tones(palette: &Palette, motion: &Motion) -> Tones {
    Tones {
        light: tinted(palette.limb_light, motion),
        base: tinted(palette.limb, motion),
        dark: tinted(palette.body_dark, motion),
        contour: tinted(palette.rim, motion).faded(0.55),
        contour_width: 2.0,
    }
}

fn ground_shadow(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let shrink = 1.0 - motion.lift * 0.012;
    let center = Point::new(motion.center.x, 232.0);
    shapes.push(Shape::Fill {
        outline: ellipse(center, 58.0 * shrink, 8.0 * shrink, 0.0, ELLIPSE_SEGMENTS),
        paint: Paint::Radial {
            center,
            radius: 58.0 * shrink,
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
                let radius = BODY_RADIUS_X + 6.0 + 15.0 * t;
                shapes.push(Shape::Stroke {
                    points: ellipse(motion.center, radius, radius, 0.0, ELLIPSE_SEGMENTS),
                    width: 3.0 * (1.0 - t) + 0.5,
                    color: palette.ring.faded((1.0 - t) * 0.8),
                    closed: true,
                });
            }
        }
        Mood::Paused => {
            let radius = BODY_RADIUS_X + 12.0;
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

fn feet(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let tones = limb_tones(palette, motion);
    for side in [-1.0_f32, 1.0] {
        let foot = motion.center.offset(side * 23.0, 55.0);
        vinyl(
            shapes,
            ellipse(foot, 19.0, 11.0, side * 0.08, SMALL_SEGMENTS),
            foot.offset(-6.0, -6.0),
            24.0,
            tones,
        );
    }
}

fn arms(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let tones = limb_tones(palette, motion);
    for (side, angle) in [(-1.0_f32, motion.arm_left), (1.0, motion.arm_right)] {
        let shoulder = motion.center.offset(
            side * (BODY_RADIUS_X - 10.0) * motion.squash_x,
            8.0 * motion.squash_y,
        );
        let direction = Point::new(side * angle.sin(), angle.cos());
        let middle = shoulder.offset(direction.x * 15.0, direction.y * 15.0);
        // `rotated` turns clockwise, so a negative turn swings the arm outward on the right.
        let outline = ellipse(middle, 12.5, 18.0, -side * angle, SMALL_SEGMENTS);
        vinyl(shapes, outline, middle.offset(-7.0, -8.0), 26.0, tones);
    }
}

fn antenna(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    /* A tall, thin stalk straight up from the crown, bending only near the
    top, so it reads as an antenna and never as a fuse. */
    let (root, bead) = antenna_ends(motion);
    let mut stalk = vec![root];
    stalk.extend(cubic(
        root,
        root.offset(0.0, -22.0 * motion.reach),
        bead.offset(-4.0, 14.0),
        bead,
        CURVE_STEPS,
    ));
    shapes.push(Shape::Stroke {
        points: stalk.clone(),
        width: 7.0,
        color: tinted(palette.rim, motion).faded(0.55),
        closed: false,
    });
    shapes.push(Shape::Stroke {
        points: stalk.clone(),
        width: 4.8,
        color: tinted(palette.limb, motion),
        closed: false,
    });
    shapes.push(Shape::Stroke {
        points: stalk.iter().map(|point| point.offset(-1.0, -0.5)).collect(),
        width: 1.6,
        color: tinted(palette.limb_light, motion).faded(0.8),
        closed: false,
    });
    if pose.mood == Mood::Working {
        // A signal climbs the stalk while Dendri acts.
        let progress = (pose.time * 1.6).rem_euclid(1.0);
        let index = ((stalk.len() - 1) as f32 * progress) as usize;
        glow(shapes, stalk[index], 9.0, palette.spark, 0.9);
    }
    let radius = 10.5 + 1.5 * motion.signal;
    glow(
        shapes,
        bead,
        radius * 1.8,
        palette.spark,
        0.8 * motion.signal,
    );
    shapes.push(Shape::Fill {
        outline: ellipse(bead, radius, radius, 0.0, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: bead.offset(-radius * 0.35, -radius * 0.4),
            radius: radius * 1.4,
            stops: vec![
                GradientStop::new(0.0, palette.spark_core),
                GradientStop::new(0.55, palette.spark),
                GradientStop::new(1.0, palette.spark.mix(tinted(palette.rim, motion), 0.35)),
            ],
        },
    });
}

/// A soft round light that fades to nothing at `radius`.
fn glow(shapes: &mut Vec<Shape>, center: Point, radius: f32, color: Color, strength: f32) {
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

fn body(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let center = motion.center;
    let radius_x = BODY_RADIUS_X * motion.squash_x;
    let radius_y = BODY_RADIUS_Y * motion.squash_y;
    let outline = gumdrop(center, radius_x, radius_y, BODY_FLARE);
    vinyl(
        shapes,
        outline,
        center.offset(-22.0, -26.0),
        BODY_RADIUS_X * 1.75,
        body_tones(palette, motion),
    );
    // Bounce light from the ground along the lower right of the vinyl.
    let bounce = center.offset(30.0, 34.0);
    shapes.push(Shape::Fill {
        outline: ellipse(bounce, 26.0, 13.0, -0.55, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: bounce,
            radius: 26.0,
            stops: vec![
                GradientStop::new(0.0, palette.rim_light.faded(0.35)),
                GradientStop::new(1.0, palette.rim_light.with_alpha(0.0)),
            ],
        },
    });
    // A broad, soft sheen: matte plastic catches light without a sharp spot.
    let sheen = center.offset(-24.0, -30.0);
    shapes.push(Shape::Fill {
        outline: ellipse(sheen, 26.0, 15.0, -0.5, SMALL_SEGMENTS),
        paint: Paint::Radial {
            center: sheen,
            radius: 26.0,
            stops: vec![
                GradientStop::new(0.0, palette.highlight.faded(0.55)),
                GradientStop::new(1.0, palette.highlight.with_alpha(0.0)),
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
    let center = motion.center.offset(0.0, -4.0);
    let look = match pose.mood {
        Mood::Thinking => Point::new(0.7, -0.8),
        _ => Point::new(pose.look.x.clamp(-1.0, 1.0), pose.look.y.clamp(-1.0, 1.0)),
    };
    // Peeking from the edge, Dendri's eyes go a little wider, curious.
    let curious = 1.0 + 0.12 * pose.tuck.clamp(0.0, 1.0);
    let openness = match pose.mood {
        Mood::Paused => 0.35,
        Mood::Error => 0.6,
        _ => blink_openness(pose.time) * curious,
    };
    let gaze = Point::new(look.x * 5.0, look.y * 4.0);
    for side in [-1.0_f32, 1.0] {
        let cheek = center.offset(side * 33.0 + gaze.x * 0.4, 18.0);
        shapes.push(Shape::Fill {
            outline: ellipse(cheek, 9.5, 5.5, 0.0, SMALL_SEGMENTS),
            paint: Paint::Radial {
                center: cheek,
                radius: 9.5,
                stops: vec![
                    GradientStop::new(0.0, palette.blush),
                    GradientStop::new(1.0, palette.blush.with_alpha(0.0)),
                ],
            },
        });
        let eye = center.offset(side * 19.0 + gaze.x, gaze.y);
        if pose.mood == Mood::Done {
            let arc = (0..=12)
                .map(|step| {
                    let angle = PI + PI * step as f32 / 12.0;
                    Point::new(eye.x + 7.5 * angle.cos(), eye.y + 3.0 + 7.0 * angle.sin())
                })
                .collect();
            shapes.push(Shape::Stroke {
                points: arc,
                width: 4.5,
                color: palette.eye,
                closed: false,
            });
            continue;
        }
        let height = (11.5 * openness).max(1.6);
        shapes.push(Shape::Fill {
            outline: ellipse(eye, 7.5, height, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        });
        if openness > 0.5 {
            shapes.push(Shape::Fill {
                outline: ellipse(eye.offset(-2.2, -4.2), 2.8, 3.2, 0.0, 12),
                paint: Paint::Solid(palette.eye_shine),
            });
        }
    }
    mouth(
        shapes,
        pose,
        motion,
        center.offset(gaze.x * 0.5, 17.0),
        palette,
    );
}

fn mouth(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, anchor: Point, palette: &Palette) {
    let talking = !matches!(pose.mood, Mood::Done | Mood::Error | Mood::Listening);
    if talking && motion.speech > 0.08 {
        // An open, rounded mouth whose height follows the syllables.
        let height = 3.0 + 7.5 * motion.speech;
        let width = 8.0 - 1.5 * motion.speech;
        let center = anchor.offset(0.0, 1.0 + height * 0.35);
        shapes.push(Shape::Fill {
            outline: ellipse(center, width, height, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        });
        // A hint of tongue keeps the open mouth from reading as a hole.
        if motion.speech > 0.45 {
            let tongue = center.offset(0.0, height * 0.45);
            shapes.push(Shape::Fill {
                outline: ellipse(tongue, width * 0.55, height * 0.32, 0.0, 12),
                paint: Paint::Solid(palette.blush.with_alpha(0.9)),
            });
        }
        return;
    }
    match pose.mood {
        Mood::Listening => shapes.push(Shape::Fill {
            outline: ellipse(anchor.offset(0.0, 1.5), 4.5, 5.5, 0.0, SMALL_SEGMENTS),
            paint: Paint::Solid(palette.eye),
        }),
        Mood::Done => {
            // An open grin: a half disc, flat side up.
            let mut outline = vec![anchor.offset(-9.0, -1.0), anchor.offset(9.0, -1.0)];
            outline.extend((1..12).map(|step| {
                let angle = PI * step as f32 / 12.0;
                anchor.offset(9.0 * angle.cos(), -1.0 + 9.0 * angle.sin())
            }));
            shapes.push(Shape::Fill {
                outline,
                paint: Paint::Solid(palette.eye),
            });
        }
        _ => {
            let (width, depth) = match pose.mood {
                // A flat, wavering line reads as worried at small sizes.
                Mood::Error => (7.0, -3.0 + 1.5 * (pose.time * 9.0).sin()),
                Mood::Paused => (5.0, 0.5),
                _ => (7.0, 5.0),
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
                width: 3.2,
                color: palette.eye,
                closed: false,
            });
        }
    }
}

fn effects(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    match pose.mood {
        Mood::Thinking => {
            // Three dots rise beside the head, one after another.
            for index in 0..3 {
                let t = (pose.time * 0.8 - index as f32 * 0.33).rem_euclid(1.0);
                let point = motion
                    .center
                    .offset(-48.0 - 6.0 * index as f32, -50.0 - 12.0 * index as f32);
                let radius = 3.0 + 1.5 * index as f32;
                shapes.push(Shape::Fill {
                    outline: ellipse(point, radius, radius, 0.0, 12),
                    paint: Paint::Solid(palette.ring.faded(0.35 + 0.65 * (t * PI).sin())),
                });
            }
        }
        Mood::Done if pose.mood_age < 1.2 => {
            let progress = pose.mood_age / 1.2;
            for index in 0..6 {
                let angle = index as f32 * TAU / 6.0 + 0.3;
                let distance = BODY_RADIUS_X + 10.0 + 26.0 * progress;
                let point = motion
                    .center
                    .offset(distance * angle.cos(), distance * angle.sin() * 0.85);
                let color = if index % 2 == 0 {
                    palette.spark
                } else {
                    palette.ring
                };
                shapes.push(Shape::Fill {
                    outline: star(point, 9.0 * (1.0 - progress * 0.6), 3.0),
                    paint: Paint::Solid(color.faded(1.0 - progress)),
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

fn move_shape(shape: &mut Shape, dx: f32, dy: f32) {
    let points = match shape {
        Shape::Fill { outline, paint } => {
            match paint {
                Paint::Solid(_) => {}
                Paint::Radial { center, .. } => *center = center.offset(dx, dy),
                Paint::Linear { from, to, .. } => {
                    *from = from.offset(dx, dy);
                    *to = to.offset(dx, dy);
                }
            }
            outline
        }
        Shape::Stroke { points, .. } => points,
    };
    points
        .iter_mut()
        .for_each(|point| *point = point.offset(dx, dy));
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

fn rotate_paint(paint: &mut Paint, pivot: Point, radians: f32) {
    match paint {
        Paint::Solid(_) => {}
        Paint::Radial { center, .. } => *center = center.rotated(pivot, radians),
        Paint::Linear { from, to, .. } => {
            *from = from.rotated(pivot, radians);
            *to = to.rotated(pivot, radians);
        }
    }
}

fn rotate_shape(shape: &mut Shape, pivot: Point, radians: f32) {
    match shape {
        Shape::Fill { outline, paint } => {
            outline
                .iter_mut()
                .for_each(|point| *point = point.rotated(pivot, radians));
            rotate_paint(paint, pivot, radians);
        }
        Shape::Stroke { points, .. } => points
            .iter_mut()
            .for_each(|point| *point = point.rotated(pivot, radians)),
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
            rim_light: color,
            blush: color,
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
        let poses = [
            (1.0, 1.0, 0.0, 0.0),
            (1.0, 0.0, 0.0, 0.0),
            (0.0, 0.0, 1.0, 1.0),
            (0.0, 0.0, 1.0, -1.0),
            (1.0, 0.0, 1.0, 1.0),
            (1.0, 1.0, 0.5, -1.0),
        ];
        for mood in ALL {
            for (hover, press, tuck, edge) in poses {
                for step in 0..200 {
                    let time = step as f32 * 0.05;
                    let pose = Pose {
                        mood,
                        time,
                        mood_age: time,
                        look: Point::new(1.0, -1.0),
                        hover,
                        press,
                        tuck,
                        edge,
                        talk: 1.0 - tuck,
                    };
                    let (min, max) = bounds(&draw(&pose, &palette()));
                    assert!(
                        min.x >= 0.0 && min.y >= 0.0,
                        "{mood:?} at {time} (tuck {tuck}, edge {edge}) leaves the square: {min:?}"
                    );
                    assert!(
                        max.x <= DESIGN_SIZE && max.y <= DESIGN_SIZE,
                        "{mood:?} at {time} (tuck {tuck}, edge {edge}) leaves the square: {max:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pointer_points_with_its_antenna_bead() {
        for mood in ALL {
            for step in 0..60 {
                let pose = Pose {
                    time: step as f32 * 0.07,
                    mood_age: step as f32 * 0.07,
                    press: (step % 3) as f32 * 0.5,
                    ..Pose::still(mood)
                };
                let shapes = draw_pointer(&pose, &palette());
                assert_eq!(shapes.len() + 1, draw(&pose, &palette()).len());
                // The bead is the last plain round fill of the antenna; its center is the origin.
                let beads = shapes.iter().filter(|shape| match shape {
                    Shape::Fill { outline, .. } => {
                        let middle = crate::centroid(outline);
                        middle.distance(Point::new(0.0, 0.0)) < 0.5
                    }
                    Shape::Stroke { .. } => false,
                });
                assert!(
                    beads.count() >= 1,
                    "{mood:?}: nothing is drawn at the hot spot"
                );
                let (min, max) = bounds(&shapes);
                assert!(max.y - min.y <= POINTER_UNITS * 1.25, "{mood:?} at {step}");
            }
        }
    }

    #[test]
    fn talking_opens_the_mouth_and_settles_when_it_stops() {
        let quiet = Pose {
            time: 1.0,
            ..Pose::still(Mood::Idle)
        };
        let quiet_count = draw(&quiet, &palette()).len();
        let opened = (0..120).any(|step| {
            let talking = Pose {
                time: step as f32 * 0.03,
                talk: 1.0,
                ..Pose::still(Mood::Idle)
            };
            draw(&talking, &palette()).len() > quiet_count
        });
        assert!(opened, "the mouth never opened while talking");
        let closed_gap = (0..120).any(|step| syllable(step as f32 * 0.03) < 0.08);
        assert!(closed_gap, "the mouth never closed between syllables");
        let stopped = Pose { talk: 0.0, ..quiet };
        assert_eq!(draw(&stopped, &palette()), draw(&quiet, &palette()));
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
    fn hovering_raises_the_waving_arm() {
        let quiet = Pose {
            time: WAVE_LENGTH + 1.0,
            ..Pose::still(Mood::Idle)
        };
        let greeted = Pose {
            hover: 1.0,
            ..quiet
        };
        let rest = motion(&quiet, &palette());
        let waving = motion(&greeted, &palette());
        assert!(waving.arm_right > rest.arm_right + 1.0);
        assert!((waving.arm_left - rest.arm_left).abs() < 0.1);
    }

    #[test]
    fn tucked_ion_peeks_toward_the_middle_of_the_screen() {
        let head = |pose: &Pose| {
            let shapes = draw(pose, &palette());
            let (min, max) = bounds(&shapes[1..]);
            (min.x + max.x) / 2.0
        };
        let standing = Pose {
            edge: 1.0,
            ..Pose::still(Mood::Idle)
        };
        let peeking_left = Pose {
            tuck: 1.0,
            ..standing
        };
        let peeking_right = Pose {
            edge: -1.0,
            ..peeking_left
        };
        assert!(head(&peeking_left) < head(&standing) - 10.0);
        assert!(head(&peeking_right) > head(&standing) + 10.0);
    }

    #[test]
    fn tucked_ion_stays_awake_and_stops_waving() {
        let awake = Pose {
            hover: 1.0,
            ..Pose::still(Mood::Idle)
        };
        let peeking = Pose {
            tuck: 1.0,
            edge: 1.0,
            ..awake
        };
        let eye_height = |pose: &Pose| {
            let mut shapes = Vec::new();
            face(&mut shapes, pose, &motion(pose, &palette()), &palette());
            // Shapes per side: cheek, eye, shine. The eye is the second shape.
            let (min, max) = bounds(&shapes[1..2]);
            max.y - min.y
        };
        assert!(eye_height(&peeking) >= eye_height(&awake));
        assert!(motion(&peeking, &palette()).arm_right < ARM_REST);
    }
}
