use std::f32::consts::{PI, TAU};

use crate::geometry::{cubic, ellipse, Color, GradientStop, Paint, Point, Shape};

/// Side of the square the mascot is designed in. Renderers scale from here.
pub const DESIGN_SIZE: f32 = 256.0;

/** The middle of Dendri's round body. It sits lower than the middle of the
design square, which also holds the antenna, so what stands beside Dendri
lines up with this point. */
pub const BODY_CENTER: Point = Point::new(128.0, 160.0);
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
/// The free arm flung up and out with the effort of a press or a drag.
const ARM_REACH: f32 = 2.5;
/// The pointing arm reaches up and out to the left, like a system pointer.
const ARM_POINT: f32 = 2.3;
/// Distance from the shoulder to the middle of an arm, and half its length.
const ARM_OFFSET: f32 = 15.0;
const ARM_HALF_LENGTH: f32 = 18.0;
/// How much shorter the pointing arm gets at the bottom of a press, so the body leans in.
const PRESS_SHORTEN: f32 = 0.3;
/// How much longer it gets while holding on, as the body pulls back.
const HOLD_STRETCH: f32 = 0.18;
/// How high a foot lifts on each step, and how far it reaches forward and back.
const STEP_LIFT: f32 = 13.0;
const STEP_REACH: f32 = 10.0;
/// How far the body rises on each step.
const WALK_BOB: f32 = 4.0;
/// How far the free arm swings with the steps, in radians.
const WALK_ARM_SWING: f32 = 0.45;
/// How far into a press Dendri squeezes its eyes shut with the effort.
const SQUINT_FROM: f32 = 0.35;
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
/// How far Dendri leans toward the screen while hearing, in radians.
const HEAR_LEAN: f32 = 0.2;
/// The arm cupped to the head while hearing.
const ARM_CUPPED: f32 = 2.2;
/// How much the bead grows at the loudest voice.
const HEAR_SWELL: f32 = 4.5;
/// Seconds Dendri takes to move from one mood's pose into the next.
const MOOD_BLEND: f32 = 0.35;

/// What Dendri is doing, which drives every animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mood {
    #[default]
    Idle,
    /// Attentive while the user types to Dendri.
    Listening,
    /** Taking down what the user says aloud: leaning toward the screen with a
    hand cupped to its head, antenna perked and the bead pulsing with the voice. */
    Hearing,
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
    /** The mood before `mood`. For a moment after a change Dendri moves from
    that pose into the new one instead of jumping. */
    pub previous: Mood,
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
    /** 0..=1, how hard Dendri holds on, as its pointer does through a drag: arms
    up, body stretched, antenna bent back by the pull and a determined face. */
    pub hold: f32,
    /** 0..=1, how far Dendri reaches its left hand out to point, as its pointer
    does: the hand is what presses and holds. */
    pub point: f32,
    /** 0..=1, how much Dendri is walking, and where it is in its stride in
    radians: each half turn is one step. Feet lift in turn, the body bobs and
    the free arm swings. */
    pub walk: f32,
    pub stride: f32,
    /// 0..=1, how loud the user's voice is while Dendri hears it.
    pub hear: f32,
    /** 0..=1, how busy Dendri is making out words it already heard while it
    keeps listening; thinking dots rise beside its head. */
    pub mull: f32,
}

impl Pose {
    pub fn still(mood: Mood) -> Self {
        Self {
            mood,
            previous: mood,
            time: 0.0,
            mood_age: 10.0,
            look: Point::new(0.0, 0.0),
            hover: 0.0,
            press: 0.0,
            tuck: 0.0,
            edge: 0.0,
            talk: 0.0,
            hold: 0.0,
            point: 0.0,
            walk: 0.0,
            stride: 0.0,
            hear: 0.0,
            mull: 0.0,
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
    /// 0..=1, how far the left arm points; it is drawn in front of the body then.
    point: f32,
    /// Length of the pointing arm, 1 at rest.
    point_length: f32,
    /// 0..=1, how much Dendri is walking, and its stride in radians.
    walk: f32,
    stride: f32,
    /// Antenna length (1 at rest) and lean (radians, positive leans right).
    reach: f32,
    lean: f32,
    /// Whole-body lean out of the screen edge, clockwise in radians.
    peek: f32,
    /// 0..=1, how far the mouth is open while talking.
    speech: f32,
    /// 0..=1, how loud the voice Dendri hears is, and which way the screen lies (-1 or 1).
    hear: f32,
    facing: f32,
    /// 0..=1, how far Dendri has moved into its current mood; its effects fade in with it.
    arrive: f32,
}

/// Draws Dendri for one frame, back to front, in `DESIGN_SIZE` units.
pub fn draw(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    draw_parts(pose, palette, true)
}

/// Dendri as the app's icon: the same Dendri without the shadow on the ground, which it has no ground for.
pub fn draw_icon(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    draw_parts(pose, palette, false)
}

/** How tall Dendri's pointer is from the antenna bead to the feet, in design
units, so the app can scale it to a size in points. */
pub const POINTER_UNITS: f32 = 200.0;

/** Dendri as its own pointer: the whole mascot in the air, without its ground
shadow, reaching out its left hand, moved so the tip of that hand sits at the
origin. The hand is what presses and holds, so the app places the origin on
the spot Dendri acts on. */
pub fn draw_pointer(pose: &Pose, palette: &Palette) -> Vec<Shape> {
    let pose = Pose {
        point: 1.0,
        ..*pose
    };
    let mut shapes = draw_parts(&pose, palette, false);
    let motion = motion(&pose, palette);
    let tip = placed(&pose, &motion, hand_tip(&motion));
    shapes
        .iter_mut()
        .for_each(|shape| move_shape(shape, -tip.x, -tip.y));
    shapes
}

/// Where the middle of Dendri's body is in this pose, with every bob and lean, and half its width.
pub fn body(pose: &Pose, palette: &Palette) -> (Point, f32) {
    let motion = motion(pose, palette);
    (
        placed(pose, &motion, motion.center),
        BODY_RADIUS_X * motion.squash_x * hover_zoom(pose),
    )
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
    torso(&mut shapes, &motion, palette);
    face(&mut shapes, pose, &motion, palette);
    hand(&mut shapes, pose, &motion, palette);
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

/// 0..=1, how far into the occasional idle wave Dendri is.
fn idle_wave(time: f32) -> f32 {
    let phase = time.rem_euclid(WAVE_PERIOD);
    if phase < WAVE_LENGTH {
        (phase / WAVE_LENGTH * PI).sin().min(1.0)
    } else {
        0.0
    }
}

/** The frame's motion, moving smoothly out of the previous mood's pose for a
moment after the mood changes. */
fn motion(pose: &Pose, palette: &Palette) -> Motion {
    let current = mood_motion(pose, palette);
    let progress = (pose.mood_age.max(0.0) / MOOD_BLEND).min(1.0);
    if pose.previous == pose.mood || progress >= 1.0 {
        return current;
    }
    // The previous mood had been going for a while, so its one-off moves are over.
    let before = mood_motion(
        &Pose {
            mood: pose.previous,
            mood_age: 10.0,
            ..*pose
        },
        palette,
    );
    // Smoothstep: it eases out of the old pose and settles into the new one.
    let blend = progress * progress * (3.0 - 2.0 * progress);
    blended(&before, &current, blend)
}

/// `before` moved `amount` of the way to `after`.
fn blended(before: &Motion, after: &Motion, amount: f32) -> Motion {
    let mix = |from: f32, to: f32| from + (to - from) * amount;
    Motion {
        center: Point::new(
            mix(before.center.x, after.center.x),
            mix(before.center.y, after.center.y),
        ),
        squash_x: mix(before.squash_x, after.squash_x),
        squash_y: mix(before.squash_y, after.squash_y),
        lift: mix(before.lift, after.lift),
        signal: mix(before.signal, after.signal),
        arm_left: mix(before.arm_left, after.arm_left),
        arm_right: mix(before.arm_right, after.arm_right),
        point_length: mix(before.point_length, after.point_length),
        reach: mix(before.reach, after.reach),
        lean: mix(before.lean, after.lean),
        peek: mix(before.peek, after.peek),
        speech: mix(before.speech, after.speech),
        hear: mix(before.hear, after.hear),
        arrive: amount,
        ..*after
    }
}

fn mood_motion(pose: &Pose, palette: &Palette) -> Motion {
    let time = pose.time;
    let age = pose.mood_age.max(0.0);
    let tuck = pose.tuck.clamp(0.0, 1.0);
    let hover = pose.hover.clamp(0.0, 1.0);
    let press = pose.press.clamp(0.0, 1.0);
    let hold = pose.hold.clamp(0.0, 1.0);
    let effort = press.max(hold);
    // Holding on, Dendri tugs a little, as if the thing it drags pulls back.
    let tug = hold * (time * 7.0).sin();
    let breath_speed = match pose.mood {
        Mood::Working => 2.4,
        Mood::Listening | Mood::Hearing | Mood::Thinking => 1.4,
        Mood::Paused => 0.6,
        _ => 1.0 - 0.4 * tuck,
    };
    let breath = (time * TAU / 3.2 * breath_speed).sin();
    let talk = pose.talk.clamp(0.0, 1.0);
    let speech = talk * syllable(time);
    let phrase = talk * (time * TAU * PHRASE_RATE / 2.0).sin();
    let hearing = pose.mood == Mood::Hearing;
    let hear = if hearing {
        pose.hear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // The screen lies away from the edge Dendri is docked on.
    let facing = if pose.edge > 0.0 { -1.0 } else { 1.0 };
    let mut lift = 4.0 * hover + 2.5 * speech + 3.0 * hear;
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
    /* Hearing, Dendri leans in toward the screen, a little further when the voice
    is loud. Peeking from the edge already leans it that way, so it adds less. */
    let peek = if hearing {
        peek + facing * (1.0 - 0.7 * tuck) * (HEAR_LEAN + 0.04 * hear + 0.015 * (time * 1.7).sin())
    } else {
        peek
    };
    let tint = match pose.mood {
        Mood::Paused => Some((palette.paused, 0.3)),
        Mood::Error => Some((palette.error, 0.15 + 0.4 * (-age * 1.5).exp())),
        _ => None,
    };
    let signal = match pose.mood {
        Mood::Thinking => 0.6 + 0.4 * (time * 5.0).sin().abs(),
        Mood::Working => 0.75 + 0.25 * (time * 11.0).sin(),
        Mood::Listening => 0.9,
        Mood::Hearing => 0.3 + 0.7 * hear,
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
        // One hand cupped to the side of the head that faces the screen.
        Mood::Hearing => {
            let cupped = ARM_CUPPED + 0.06 * breath;
            let resting = ARM_REST + 0.15;
            if facing > 0.0 {
                (resting, cupped)
            } else {
                (cupped, resting)
            }
        }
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
    // Pressing or holding, the free arm goes up and out with the effort.
    let reach_up = |angle: f32, wobble: f32| angle + (ARM_REACH - angle) * effort + 0.08 * wobble;
    let point = pose.point.clamp(0.0, 1.0);
    let arm_left = reach_up(arm_left, tug) * (1.0 - point) + (ARM_POINT + 0.04 * tug) * point;
    let arm_right = reach_up(arm_right, -tug);
    let point_length = 1.0 - PRESS_SHORTEN * press + HOLD_STRETCH * hold;
    let walk = pose.walk.clamp(0.0, 1.0);
    // The free arm swings with the steps, against the leading foot.
    let arm_right = arm_right + walk * WALK_ARM_SWING * pose.stride.cos();
    let (reach, lean) = match pose.mood {
        Mood::Listening => (1.08, -0.1),
        // The antenna perks up tall and tips toward the voice, quivering as it gets louder.
        Mood::Hearing => (
            1.12 - 0.1 * tuck + 0.04 * hear,
            facing * (1.0 - 0.8 * tuck) * (0.22 + 0.05 * (time * 2.2).sin())
                + 0.07 * hear * (time * 17.0).sin(),
        ),
        Mood::Error | Mood::Paused => (0.85, 0.55),
        _ => (
            1.0 + 0.05 * hover - 0.06 * tuck + 0.03 * speech,
            // The antenna trails behind the lean, so the peek reads as motion.
            0.08 * (time * 1.5).sin() + 0.25 * edge * tuck + 0.06 * phrase,
        ),
    };
    Motion {
        center: BODY_CENTER.offset(
            shake,
            -lift - 1.5 * breath + 6.0 * press + 2.0 * tug
                - walk * WALK_BOB * pose.stride.sin().abs(),
        ),
        squash_x: 1.0 - 0.012 * breath + 0.07 * press - 0.04 * hold,
        squash_y: 1.0 + 0.02 * breath - 0.09 * press + 0.06 * hold,
        lift,
        tint,
        signal: signal.clamp(0.0, 1.0),
        arm_left,
        arm_right,
        point,
        point_length,
        walk,
        stride: pose.stride,
        reach,
        // Holding on, the antenna bends back as if the drag pulls on it.
        lean: lean - 0.22 * hold + 0.06 * tug,
        peek: peek + 0.025 * phrase,
        speech,
        hear,
        facing,
        arrive: 1.0,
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
                    color: palette.ring.faded((1.0 - t) * 0.8 * motion.arrive),
                    closed: true,
                });
            }
        }
        Mood::Paused => {
            let radius = BODY_RADIUS_X + 12.0;
            shapes.push(Shape::Stroke {
                points: ellipse(motion.center, radius, radius, 0.0, ELLIPSE_SEGMENTS),
                width: 3.0,
                color: palette.paused.faded(0.75 * motion.arrive),
                closed: true,
            });
        }
        _ => {}
    }
}

fn feet(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let tones = limb_tones(palette, motion);
    for side in [-1.0_f32, 1.0] {
        // Feet take turns: one lifts and swings forward while the other carries the body.
        let phase = motion.stride + if side < 0.0 { 0.0 } else { PI };
        let lift = motion.walk * STEP_LIFT * phase.sin().max(0.0);
        let swing = motion.walk * STEP_REACH * phase.cos();
        let foot = motion.center.offset(
            side * 23.0 + swing,
            55.0 - lift + motion.walk * WALK_BOB * motion.stride.sin().abs(),
        );
        vinyl(
            shapes,
            ellipse(foot, 19.0, 11.0, side * 0.08, SMALL_SEGMENTS),
            foot.offset(-6.0, -6.0),
            24.0,
            tones,
        );
    }
}

/// Where one arm sits: its middle, the direction it points and its length.
struct Arm {
    middle: Point,
    direction: Point,
    half_length: f32,
    angle: f32,
    side: f32,
}

fn arm(motion: &Motion, side: f32, angle: f32, length: f32) -> Arm {
    let shoulder = motion.center.offset(
        side * (BODY_RADIUS_X - 10.0) * motion.squash_x,
        8.0 * motion.squash_y,
    );
    let direction = Point::new(side * angle.sin(), angle.cos());
    let offset = ARM_OFFSET * length;
    Arm {
        middle: shoulder.offset(direction.x * offset, direction.y * offset),
        direction,
        half_length: ARM_HALF_LENGTH * length,
        angle,
        side,
    }
}

fn pointing_arm(motion: &Motion) -> Arm {
    arm(motion, -1.0, motion.arm_left, motion.point_length)
}

/// The tip of the pointing hand, where Dendri's pointer presses and holds.
fn hand_tip(motion: &Motion) -> Point {
    let arm = pointing_arm(motion);
    arm.middle.offset(
        arm.direction.x * arm.half_length,
        arm.direction.y * arm.half_length,
    )
}

fn draw_arm(shapes: &mut Vec<Shape>, arm: &Arm, tones: Tones) {
    // `rotated` turns clockwise, so a negative turn swings the arm outward on the right.
    let outline = ellipse(
        arm.middle,
        12.5,
        arm.half_length,
        -arm.side * arm.angle,
        SMALL_SEGMENTS,
    );
    vinyl(shapes, outline, arm.middle.offset(-7.0, -8.0), 26.0, tones);
}

/// Both arms behind the body, except a pointing arm, which `hand` draws in front.
fn arms(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
    let tones = limb_tones(palette, motion);
    if motion.point < 0.5 {
        draw_arm(shapes, &arm(motion, -1.0, motion.arm_left, 1.0), tones);
    }
    draw_arm(shapes, &arm(motion, 1.0, motion.arm_right, 1.0), tones);
}

/** The pointing arm, in front of the body so the hand reads clearly, with a
cyan touch glow at the fingertip while it presses or holds. */
fn hand(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    if motion.point < 0.5 {
        return;
    }
    let pointing = pointing_arm(motion);
    draw_arm(shapes, &pointing, limb_tones(palette, motion));
    let touch = pose.press.max(pose.hold).clamp(0.0, 1.0);
    let tip = hand_tip(motion);
    glow(
        shapes,
        tip,
        10.0 + 8.0 * touch,
        palette.spark,
        0.25 + 0.7 * touch,
    );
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
    if motion.hear > 0.01 {
        // The voice lights the stalk from the crown up, brighter the louder it is.
        let lit = ((stalk.len() - 1) as f32 * (0.35 + 0.65 * motion.hear)) as usize;
        shapes.push(Shape::Stroke {
            points: stalk[..=lit].to_vec(),
            width: 4.2,
            color: palette.spark.faded(motion.hear),
            closed: false,
        });
    }
    let radius = 10.5 + 1.5 * motion.signal + HEAR_SWELL * motion.hear;
    glow(
        shapes,
        bead,
        radius * 1.8,
        palette.spark,
        0.8 * motion.signal + 0.4 * motion.hear,
    );
    // A hot inner glow that flares with the voice.
    glow(
        shapes,
        bead,
        radius * 1.25,
        palette.spark_core,
        0.9 * motion.hear,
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

fn torso(shapes: &mut Vec<Shape>, motion: &Motion, palette: &Palette) {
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
    let mull = pose.mull.clamp(0.0, 1.0);
    let look = match pose.mood {
        Mood::Thinking => Point::new(0.7, -0.8),
        // Hearing, the eyes turn to the screen, and drift up while Dendri works words out.
        Mood::Hearing => Point::new(motion.facing * (0.75 - 0.3 * mull), -0.15 - 0.55 * mull),
        _ => Point::new(pose.look.x.clamp(-1.0, 1.0), pose.look.y.clamp(-1.0, 1.0)),
    };
    // Peeking from the edge, Dendri's eyes go a little wider, curious.
    let curious = 1.0 + 0.12 * pose.tuck.clamp(0.0, 1.0);
    // Hearing, the eyes open wide.
    let curious = if pose.mood == Mood::Hearing {
        curious + 0.22 + 0.08 * motion.hear
    } else {
        curious
    };
    let squint = pose.press.clamp(0.0, 1.0) > SQUINT_FROM;
    // Holding on, the eyes narrow in concentration.
    let focus = 1.0 - 0.45 * pose.hold.clamp(0.0, 1.0);
    let openness = match pose.mood {
        Mood::Paused => 0.35,
        Mood::Error => 0.6,
        _ => blink_openness(pose.time) * curious * focus,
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
        if squint {
            // Eyes squeezed shut with effort: two chevrons pointing at each other.
            let points = vec![
                eye.offset(side * 5.0, -3.8),
                eye.offset(-side * 4.5, 0.0),
                eye.offset(side * 5.0, 3.8),
            ];
            shapes.push(Shape::Stroke {
                points,
                width: 4.0,
                color: palette.eye,
                closed: false,
            });
            continue;
        }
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
        if pose.mood == Mood::Hearing {
            // Raised brows above wide eyes read as paying attention.
            let brow = eye.offset(0.0, -height - 6.0 - 1.5 * motion.hear);
            let arc = (0..=8)
                .map(|step| {
                    let angle = PI + PI * step as f32 / 8.0;
                    Point::new(brow.x + 6.5 * angle.cos(), brow.y + 2.5 * angle.sin())
                })
                .collect();
            shapes.push(Shape::Stroke {
                points: arc,
                width: 2.6,
                color: palette.eye.faded(0.85),
                closed: false,
            });
        }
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
    if pose.press.clamp(0.0, 1.0) > SQUINT_FROM {
        // A small, tight mouth while pushing.
        shapes.push(Shape::Fill {
            outline: ellipse(anchor.offset(0.0, 2.0), 3.5, 3.0, 0.0, 12),
            paint: Paint::Solid(palette.eye),
        });
        return;
    }
    if pose.hold.clamp(0.0, 1.0) > 0.3 {
        // A flat, set mouth while holding on.
        shapes.push(Shape::Stroke {
            points: vec![anchor.offset(-6.0, 1.0), anchor.offset(6.0, 1.0)],
            width: 3.2,
            color: palette.eye,
            closed: false,
        });
        return;
    }
    let talking = !matches!(
        pose.mood,
        Mood::Done | Mood::Error | Mood::Listening | Mood::Hearing
    );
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
        // A small "ooh" that opens a little with the voice.
        Mood::Hearing => shapes.push(Shape::Fill {
            outline: ellipse(
                anchor.offset(0.0, 1.5),
                3.8 + 0.8 * motion.hear,
                4.2 + 1.8 * motion.hear,
                0.0,
                SMALL_SEGMENTS,
            ),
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
        Mood::Thinking => thinking_dots(shapes, pose, motion, palette, -1.0, 1.0),
        Mood::Hearing => {
            sound_arcs(shapes, pose, motion, palette);
            if pose.mull > 0.01 {
                // Still hearing, the dots rise on the far side from the sound arcs.
                thinking_dots(
                    shapes,
                    pose,
                    motion,
                    palette,
                    -motion.facing,
                    pose.mull.min(1.0),
                );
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

/** Sound arcs drift in from the screen side toward Dendri's head, brighter
the louder the voice, so it plainly takes the sound in. */
fn sound_arcs(shapes: &mut Vec<Shape>, pose: &Pose, motion: &Motion, palette: &Palette) {
    let head = motion.center.offset(0.0, -16.0);
    // Peeking from the edge leaves less room, so the arcs come in closer.
    let room = 1.0 - 0.6 * pose.tuck.clamp(0.0, 1.0);
    for phase in [0.0, 1.0 / 3.0, 2.0 / 3.0] {
        let t = (pose.time * 1.1 + phase).fract();
        let radius = BODY_RADIUS_X + 6.0 + (30.0 - 18.0 * t) * room;
        let spread = 0.42 + 0.14 * t;
        let points = (0..=14)
            .map(|step| {
                let angle = -spread + 2.0 * spread * step as f32 / 14.0;
                head.offset(motion.facing * radius * angle.cos(), radius * angle.sin())
            })
            .collect();
        // Each arc fades in far out and fades away as it reaches the head.
        let fade = (t * PI).sin();
        shapes.push(Shape::Stroke {
            points,
            width: 3.0 + 3.0 * motion.hear,
            color: palette
                .ring
                .faded(fade * (0.35 + 0.65 * motion.hear) * motion.arrive),
            closed: false,
        });
    }
}

/** Three dots rising beside the head, one after another, on `side` (-1 left,
1 right), at `strength` 0..=1. */
fn thinking_dots(
    shapes: &mut Vec<Shape>,
    pose: &Pose,
    motion: &Motion,
    palette: &Palette,
    side: f32,
    strength: f32,
) {
    for index in 0..3 {
        let t = (pose.time * 0.8 - index as f32 * 0.33).rem_euclid(1.0);
        let point = motion.center.offset(
            side * (48.0 + 6.0 * index as f32),
            -50.0 - 12.0 * index as f32,
        );
        let radius = 3.0 + 1.5 * index as f32;
        shapes.push(Shape::Fill {
            outline: ellipse(point, radius, radius, 0.0, 12),
            paint: Paint::Solid(
                palette
                    .ring
                    .faded(strength * motion.arrive * (0.35 + 0.65 * (t * PI).sin())),
            ),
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

    #[test]
    fn the_icon_is_dendri_without_the_shadow() {
        let pose = Pose::still(Mood::Idle);
        let whole = draw(&pose, &palette());
        let icon = draw_icon(&pose, &palette());
        let shadow = whole.len() - icon.len();
        assert!(shadow > 0);
        assert_eq!(whole[shadow..], icon[..]);
    }

    const ALL: [Mood; 8] = [
        Mood::Idle,
        Mood::Listening,
        Mood::Hearing,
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
                        previous: Mood::Hearing,
                        time,
                        mood_age: time,
                        look: Point::new(1.0, -1.0),
                        hover,
                        press,
                        tuck,
                        edge,
                        talk: 1.0 - tuck,
                        hold: press,
                        point: 0.0,
                        walk: hover,
                        stride: time * 3.0,
                        hear: (time * 3.7).sin().abs(),
                        mull: press,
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
    fn hearing_leans_toward_the_screen_and_follows_the_voice() {
        // Docked on the left the screen is to the right, so Dendri leans right.
        let quiet = Pose {
            edge: -1.0,
            ..Pose::still(Mood::Hearing)
        };
        let loud = Pose { hear: 1.0, ..quiet };
        assert!(motion(&quiet, &palette()).peek > 0.0);
        let docked_right = Pose { edge: 1.0, ..quiet };
        assert!(motion(&docked_right, &palette()).peek < 0.0);
        let (quiet_motion, loud_motion) = (motion(&quiet, &palette()), motion(&loud, &palette()));
        assert!(
            loud_motion.signal > quiet_motion.signal,
            "the bead glows with the voice"
        );
        assert!(
            loud_motion.reach > quiet_motion.reach,
            "the antenna perks up"
        );
        assert_ne!(draw(&quiet, &palette()), draw(&loud, &palette()));
        // The voice level only moves Dendri while it hears.
        let idle = Pose::still(Mood::Idle);
        assert_eq!(
            draw(&idle, &palette()),
            draw(&Pose { hear: 1.0, ..idle }, &palette())
        );
        // Working words out while still hearing adds the thinking dots.
        let mulling = Pose { mull: 1.0, ..quiet };
        assert!(draw(&mulling, &palette()).len() > draw(&quiet, &palette()).len());
    }

    #[test]
    fn a_new_mood_eases_in_instead_of_jumping() {
        let hearing = Pose {
            time: 1.0,
            ..Pose::still(Mood::Hearing)
        };
        let thinking = Pose {
            mood: Mood::Thinking,
            previous: Mood::Hearing,
            mood_age: 0.0,
            ..hearing
        };
        let start = motion(&thinking, &palette());
        let held = motion(
            &Pose {
                mood_age: 10.0,
                ..hearing
            },
            &palette(),
        );
        assert!(
            (start.arm_right - held.arm_right).abs() < 1e-4,
            "starts where it was"
        );
        assert!((start.peek - held.peek).abs() < 1e-4);
        assert_eq!(start.arrive, 0.0, "the new mood's effects start hidden");
        let halfway = motion(
            &Pose {
                mood_age: MOOD_BLEND / 2.0,
                ..thinking
            },
            &palette(),
        );
        let settled = motion(
            &Pose {
                mood_age: MOOD_BLEND,
                ..thinking
            },
            &palette(),
        );
        assert!(halfway.arm_right < start.arm_right && halfway.arm_right > settled.arm_right);
        assert_eq!(settled.arrive, 1.0);
    }

    #[test]
    fn walking_lifts_the_feet_in_turn() {
        let foot_heights = |stride: f32| {
            let motion = motion(
                &Pose {
                    walk: 1.0,
                    stride,
                    ..Pose::still(Mood::Working)
                },
                &palette(),
            );
            let left = motion.walk * STEP_LIFT * stride.sin().max(0.0);
            let right = motion.walk * STEP_LIFT * (stride + PI).sin().max(0.0);
            (left, right)
        };
        let (left, right) = foot_heights(PI / 2.0);
        assert!(left > 0.0 && right == 0.0);
        let (left, right) = foot_heights(3.0 * PI / 2.0);
        assert!(right > 0.0 && left == 0.0);
        let still = draw(&Pose::still(Mood::Working), &palette());
        let walking = draw(
            &Pose {
                walk: 1.0,
                stride: 1.0,
                ..Pose::still(Mood::Working)
            },
            &palette(),
        );
        assert_ne!(still, walking);
    }

    #[test]
    fn pressing_and_holding_change_the_pose() {
        let rest = Pose {
            time: 1.0,
            ..Pose::still(Mood::Working)
        };
        let pressing = Pose { press: 1.0, ..rest };
        let holding = Pose { hold: 1.0, ..rest };
        let resting = draw_pointer(&rest, &palette());
        assert_ne!(draw_pointer(&pressing, &palette()), resting);
        assert_ne!(draw_pointer(&holding, &palette()), resting);
        assert_ne!(
            draw_pointer(&pressing, &palette()),
            draw_pointer(&holding, &palette())
        );
        let motion_held = motion(&holding, &palette());
        let motion_rest = motion(&rest, &palette());
        assert!(
            motion_held.arm_left > motion_rest.arm_left,
            "arms reach up to hold on"
        );
        assert!(
            motion_held.squash_y > motion_rest.squash_y,
            "the body stretches"
        );
    }

    #[test]
    fn the_pointer_points_with_its_hand() {
        for mood in ALL {
            for step in 0..60 {
                let pose = Pose {
                    time: step as f32 * 0.07,
                    mood_age: step as f32 * 0.07,
                    press: (step % 3) as f32 * 0.5,
                    ..Pose::still(mood)
                };
                let shapes = draw_pointer(&pose, &palette());
                // No ground shadow, one more fill for the touch glow.
                assert_eq!(shapes.len(), draw(&pose, &palette()).len());
                // The touch glow at the fingertip is centered on the origin.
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
