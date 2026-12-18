/*!
    Dendri's pointer layer: a clear window over the display Dendri is working on
    that shows Dendri's own hand where it points, the ripple of each click, drag and scroll trails,
    and labeled boxes around what it points out. Clicks pass through it, it never
    takes focus, and it is left out of screenshots, so neither the user nor the
    model is ever blocked by it.

    The window exists only while there is something to show. It is created
    small, made a click-through layer, and only then moved over the display, so
    it never catches a click or shows a frame on the way.
*/

use std::time::Instant;

use dendri_agent::{Mark, MarkStage};
use dendri_core::theme::PointerStyle;
use dendri_desktop::ScreenRect;
use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, ViewportBuilder,
    ViewportId, WindowLevel,
};

use crate::look::{self, Look};
use crate::paint;
use crate::state::{Conversation, ShownMark, StepState};

/// The window's title. Nothing shows it; the app finds the window by it.
const TITLE: &str = "Dendri pointer layer";
/// Size of the window before it is moved over its display.
const STARTING_SIZE: f32 = 1.0;
/// Physical pixels the window may differ from its display and still be drawn on.
const SIZE_SLACK: f32 = 2.0;
/// Second ripple of a double click starts this far into the first, as a share of its length.
const RIPPLE_STAGGER: f32 = 0.28;
/// How fast a waiting target ring breathes, in cycles per second.
const WAITING_PULSE_HZ: f32 = 1.1;
/// How much a waiting target ring grows at the top of each breath.
const WAITING_PULSE_GROWTH: f32 = 0.18;
/// Length of the chevrons that show a scroll, as a share of the ring radius.
const CHEVRON_SIZE: f32 = 0.7;
/// A click presses the hand for this share of its ripple.
const PRESS_SHARE: f32 = 0.35;
/// The hand points up and to the left, like a system pointer, at this angle in degrees.
const HAND_ANGLE: f32 = 45.0;
/// Length of the pointing finger, as a share of the palm radius.
const FINGER_LENGTH: f32 = 1.35;
/// Width of the pointing finger, as a share of the palm radius.
const FINGER_WIDTH: f32 = 0.62;
/// Radius of the thumb, as a share of the palm radius.
const THUMB_SIZE: f32 = 0.42;
/// Where the thumb sits: sideways and toward the finger, as shares of the palm radius.
const THUMB_PLACE: (f32, f32) = (0.9, 0.2);
/// Radius of a curled knuckle, as a share of the palm radius.
const KNUCKLE_SIZE: f32 = 0.3;
/// Curled knuckles around the palm's front edge, in degrees past the pointing finger.
const KNUCKLES: [f32; 3] = [38.0, 72.0, 106.0];
/// How far out the knuckles sit, as a share of the palm radius; a fist pulls them in.
const KNUCKLE_REACH: (f32, f32) = (0.82, 0.1);
/// Length and width of the cuff behind the palm, and where it starts, as shares of the palm radius.
const CUFF: (f32, f32, f32) = (0.55, 1.15, 0.85);
/// Where the cuff's cyan band sits along the cuff, as a share of the palm radius.
const CUFF_BAND: f32 = 0.3;
/// Size and place of the palm's shine, as shares of the palm radius.
const SHINE: (f32, f32) = (0.28, 0.3);
/// Opacity of the palm's shine.
const SHINE_OPACITY: f32 = 0.7;
/// How far the finger reaches into the palm, as a share of the palm radius.
const FINGER_ROOT: f32 = 0.55;
/// Radius of the glowing fingertip, as a share of the finger width.
const FINGERTIP_SIZE: f32 = 0.3;

/// How long each kind of mark stays, from the theme and the user's settings.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub ripple: f32,
    pub trail: f32,
    pub linger: f32,
    pub highlight: f32,
    pub fade_in: f32,
    pub fade_out: f32,
}

impl Timing {
    fn new(style: &PointerStyle, look: &Look, highlight_secs: f32) -> Self {
        Self {
            ripple: style.ripple_seconds.max(0.01),
            trail: style.trail_seconds.max(0.01),
            linger: style.linger_seconds.max(0.0),
            highlight: highlight_secs.max(0.0),
            fade_in: look.theme.motion.fast,
            fade_out: look.theme.motion.slow,
        }
    }
}

/// Dendri's own pointer: where it is headed and whether it waits for an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct PointerState {
    pub target: (i32, i32),
    pub waiting: bool,
    pub opacity: f32,
    /// How far a click presses the hand right now, 0 to 1.
    pub press: f32,
    /// How closed the hand is around a drag right now, 0 to 1.
    pub grip: f32,
}

/// A short-lived trace of an action.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Ripple {
        at: (i32, i32),
        count: u32,
        progress: f32,
    },
    Trail {
        from: (i32, i32),
        to: (i32, i32),
        opacity: f32,
    },
    Scroll {
        at: (i32, i32),
        down: i32,
        opacity: f32,
    },
}

/// A box around something Dendri points out.
#[derive(Debug, Clone, PartialEq)]
pub struct Boxed {
    pub top_left: (i32, i32),
    pub bottom_right: (i32, i32),
    pub label: String,
    pub opacity: f32,
}

/// Everything the layer draws at one moment, in physical screen pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub pointer: Option<PointerState>,
    pub effects: Vec<Effect>,
    pub boxes: Vec<Boxed>,
    /// A point on the display to cover; the newest thing shown.
    pub anchor: Option<(i32, i32)>,
}

impl Scene {
    pub fn is_empty(&self) -> bool {
        self.pointer.is_none() && self.effects.is_empty() && self.boxes.is_empty()
    }
}

/// What the run looks like right now, as far as the layer cares.
#[derive(Debug, Clone, Copy)]
pub struct RunState {
    pub running: bool,
    /// Dendri waits for the user to allow the call it last planned.
    pub waiting: bool,
    /// When the last run ended, to fade out what it left.
    pub ended_at: Option<Instant>,
}

fn seconds_since(now: Instant, then: Instant) -> f32 {
    now.saturating_duration_since(then).as_secs_f32()
}

/// Opacity of something `age` seconds old that lasts `life`, fading in and out.
fn life_opacity(age: f32, life: f32, timing: &Timing) -> f32 {
    if age >= life {
        return 0.0;
    }
    let fade_in = if timing.fade_in > 0.0 {
        (age / timing.fade_in).min(1.0)
    } else {
        1.0
    };
    let left = life - age;
    let fade_out = if timing.fade_out > 0.0 {
        (left / timing.fade_out).min(1.0)
    } else {
        1.0
    };
    fade_in.min(fade_out)
}

/// How far the hand is pressed and closed by the action it last took.
fn hand_motion(shown: &ShownMark, timing: &Timing, now: Instant) -> (f32, f32) {
    if shown.stage != MarkStage::Doing {
        return (0.0, 0.0);
    }
    let age = seconds_since(now, shown.at);
    match &shown.mark {
        Mark::Click { count, .. } => {
            let press_length = timing.ripple * PRESS_SHARE;
            let press = (0..(*count).max(1))
                .map(|index| {
                    let local =
                        (age - index as f32 * RIPPLE_STAGGER * timing.ripple) / press_length;
                    if (0.0..1.0).contains(&local) {
                        (local * std::f32::consts::PI).sin()
                    } else {
                        0.0
                    }
                })
                .fold(0.0, f32::max);
            (press, 0.0)
        }
        Mark::Drag { .. } => (0.0, (1.0 - age / timing.trail).clamp(0.0, 1.0)),
        _ => (0.0, 0.0),
    }
}

/// Works out what to draw from the run's marks at `now`.
pub fn scene(marks: &[ShownMark], run: RunState, timing: &Timing, now: Instant) -> Scene {
    let mut scene = Scene::default();
    let newest_pointer = marks
        .iter()
        .rev()
        .find_map(|shown| shown.mark.pointer().map(|target| (shown, target)));
    if let Some((shown, target)) = newest_pointer {
        let rest_from = match run.ended_at {
            Some(ended) if !run.running => ended.max(shown.at),
            _ => shown.at,
        };
        let opacity = if run.running {
            1.0
        } else if timing.linger > 0.0 {
            (1.0 - seconds_since(now, rest_from) / timing.linger).max(0.0)
        } else {
            0.0
        };
        let is_newest = marks.last().is_some_and(|last| std::ptr::eq(last, shown));
        if opacity > 0.0 {
            let (press, grip) = hand_motion(shown, timing, now);
            scene.pointer = Some(PointerState {
                target,
                waiting: run.waiting && is_newest && shown.stage == MarkStage::Planned,
                opacity,
                press,
                grip,
            });
        }
    }
    for shown in marks.iter().filter(|shown| shown.stage == MarkStage::Doing) {
        let age = seconds_since(now, shown.at);
        match &shown.mark {
            Mark::Click { at, count } => {
                let extra = (*count).saturating_sub(1) as f32 * RIPPLE_STAGGER;
                let progress = age / timing.ripple;
                if progress < 1.0 + extra {
                    scene.effects.push(Effect::Ripple {
                        at: *at,
                        count: *count,
                        progress,
                    });
                }
            }
            Mark::Drag { from, to } if age < timing.trail => scene.effects.push(Effect::Trail {
                from: *from,
                to: *to,
                opacity: 1.0 - age / timing.trail,
            }),
            Mark::Scroll { at, down } if age < timing.trail && *down != 0 => {
                scene.effects.push(Effect::Scroll {
                    at: *at,
                    down: *down,
                    opacity: 1.0 - age / timing.trail,
                });
            }
            Mark::Area {
                top_left,
                bottom_right,
                label,
            } => {
                let opacity = life_opacity(age, timing.highlight, timing);
                if opacity > 0.0 {
                    scene.boxes.push(Boxed {
                        top_left: *top_left,
                        bottom_right: *bottom_right,
                        label: label.clone(),
                        opacity,
                    });
                }
            }
            _ => {}
        }
    }
    let shown_anchor = |shown: &&ShownMark| {
        let age = seconds_since(now, shown.at);
        age < timing.highlight.max(timing.trail).max(timing.linger) || run.running
    };
    scene.anchor = marks
        .iter()
        .rev()
        .find(shown_anchor)
        .map(|shown| shown.mark.anchor());
    scene
}

/// What the layer needs from the app each frame.
pub struct LayerView<'a> {
    pub look: &'a Look,
    pub conversation: &'a Conversation,
    pub enabled: bool,
    pub highlight_secs: f32,
}

#[derive(Default)]
pub struct PointerLayer {
    /// The display the layer covers, in physical pixels.
    area: Option<ScreenRect>,
    pub open: bool,
}

impl PointerLayer {
    fn id() -> ViewportId {
        ViewportId::from_hash_of("dendri-pointer-layer")
    }

    /// Shows the layer while there is something to draw; closes it otherwise.
    pub fn show(&mut self, ctx: &egui::Context, view: LayerView<'_>) {
        self.open = false;
        // Only Windows has a layer that clicks pass through without blanking it.
        if !cfg!(windows) || !view.enabled {
            return;
        }
        let timing = Timing::new(&view.look.theme.pointer, view.look, view.highlight_secs);
        let conversation = view.conversation;
        let run = RunState {
            running: conversation.is_running(),
            waiting: conversation.approval.is_some(),
            ended_at: conversation.outcome.as_ref().map(|(_, at)| *at),
        };
        let scene = scene(&conversation.marks, run, &timing, Instant::now());
        let Some(anchor) = scene.anchor.filter(|_| !scene.is_empty()) else {
            self.area = None;
            return;
        };
        let Some(area) = self.area_for(anchor) else {
            return;
        };
        self.open = true;
        let label = conversation
            .steps()
            .next_back()
            .filter(|step| step.state == StepState::Running)
            .map(|step| step.label().to_owned());
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_taskbar(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size([STARTING_SIZE, STARTING_SIZE]);
        let look = view.look;
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            // Keeps animating; the window closes as soon as nothing is left to show.
            ctx.request_repaint();
            if !dendri_desktop::cover_with_layer(TITLE, area) || !covers(&ctx, area) {
                return;
            }
            let painter = ctx.layer_painter(egui::LayerId::background());
            let canvas = Canvas {
                painter: &painter,
                look,
                style: &look.theme.pointer,
                area,
                pixels_per_point: ctx.pixels_per_point(),
            };
            canvas.draw(&ctx, &scene, label.as_deref());
        });
    }

    /// The display holding `anchor`, looked up only when the anchor leaves the current one.
    fn area_for(&mut self, anchor: (i32, i32)) -> Option<ScreenRect> {
        if let Some(area) = self.area.filter(|area| area.contains(anchor)) {
            return Some(area);
        }
        let displays = match dendri_desktop::displays() {
            Ok(displays) => displays,
            Err(error) => {
                tracing::debug!(%error, "no display for the pointer layer");
                return None;
            }
        };
        let display = displays
            .iter()
            .find(|display| ScreenRect::from(*display).contains(anchor))
            .or_else(|| displays.iter().find(|display| display.primary))?;
        self.area = Some(ScreenRect::from(display));
        self.area
    }
}

/// Whether the window already spans `area`, so points land where they belong.
fn covers(ctx: &egui::Context, area: ScreenRect) -> bool {
    let size = ctx.viewport_rect().size() * ctx.pixels_per_point();
    (size.x - area.width as f32).abs() <= SIZE_SLACK
        && (size.y - area.height as f32).abs() <= SIZE_SLACK
}

/// Where and how the hand is drawn this frame.
struct HandPose {
    /// The fingertip, which is the hot spot.
    tip: Pos2,
    /// Direction from the fingertip back to the wrist, in radians.
    angle: f32,
    /// Size of the whole hand, 1 at rest.
    scale: f32,
    /// How closed the hand is, 0 to 1.
    grip: f32,
}

/// Draws a scene on the layer, mapping screen pixels to the layer's points.
struct Canvas<'a> {
    painter: &'a Painter,
    look: &'a Look,
    style: &'a PointerStyle,
    area: ScreenRect,
    pixels_per_point: f32,
}

impl Canvas<'_> {
    fn point(&self, (x, y): (i32, i32)) -> Pos2 {
        let scale = self.pixels_per_point.max(f32::EPSILON);
        Pos2::new(
            (x - self.area.x) as f32 / scale,
            (y - self.area.y) as f32 / scale,
        )
    }

    fn spark(&self) -> Color32 {
        look::color(self.look.theme.mascot.spark)
    }

    fn accent(&self) -> Color32 {
        self.look.accent()
    }

    fn draw(&self, ctx: &egui::Context, scene: &Scene, label: Option<&str>) {
        for boxed in &scene.boxes {
            self.boxed(boxed);
        }
        for effect in &scene.effects {
            match effect {
                Effect::Ripple {
                    at,
                    count,
                    progress,
                } => self.ripple(*at, *count, *progress),
                Effect::Trail { from, to, opacity } => self.trail(*from, *to, *opacity),
                Effect::Scroll { at, down, opacity } => self.scroll(*at, *down, *opacity),
            }
        }
        if let Some(pointer) = &scene.pointer {
            self.pointer(ctx, pointer, label);
        }
    }

    /// Dendri's hand glides to its target, with the step it is on beside it.
    fn pointer(&self, ctx: &egui::Context, pointer: &PointerState, label: Option<&str>) {
        let target = self.point(pointer.target);
        let glide = self.style.glide_seconds;
        let id = PointerLayer::id().0.with("pointer");
        let tip = Pos2::new(
            self.look.glide(ctx, id.with("x"), target.x, glide),
            self.look.glide(ctx, id.with("y"), target.y, glide),
        );
        let fade = pointer.opacity;
        let clock = self.look.clock(ctx);
        let still = self.look.reduce_motion;
        let mut glow_radius = self.style.glow_radius;
        let outline = if pointer.waiting {
            let breath = (clock * WAITING_PULSE_HZ * std::f32::consts::TAU).sin();
            glow_radius *= 1.0 + WAITING_PULSE_GROWTH * (0.5 + 0.5 * breath);
            self.accent()
        } else {
            look::color(self.look.theme.mascot.rim)
        };
        let resting = pointer.press == 0.0 && pointer.grip == 0.0;
        let bob = if still || !resting {
            0.0
        } else {
            self.style.bob_points * (clock * self.style.bob_hz * std::f32::consts::TAU).sin()
        };
        let lean = if still {
            0.0
        } else {
            ((target.x - tip.x) * self.style.tilt_per_point)
                .clamp(-self.style.tilt_degrees, self.style.tilt_degrees)
        };
        let pose = HandPose {
            tip: tip + Vec2::new(0.0, bob),
            angle: (HAND_ANGLE + lean).to_radians(),
            scale: 1.0 - self.style.press_depth.clamp(0.0, 1.0) * pointer.press,
            grip: pointer.grip,
        };
        paint::glow(
            self.painter,
            pose.tip,
            glow_radius,
            look::color(self.look.theme.palette.glow).gamma_multiply(fade),
        );
        self.hand(&pose, outline.gamma_multiply(fade), fade);
        if let Some(text) = label.filter(|text| !text.trim().is_empty()) {
            let reach = self.style.hand_size * (FINGER_LENGTH + 2.0);
            let offset = Vec2::splat(reach * 0.5 + self.style.label_gap);
            self.pill(tip + offset, text, fade, false);
        }
    }

    /**
        Draws Dendri's hand: a violet mitten with one pointing finger whose tip
        is the hot spot, a thumb, curled knuckles and a cuff, outlined in the
        mascot's rim color like the mascot itself.
    */
    fn hand(&self, pose: &HandPose, outline: Color32, fade: f32) {
        let mascot = &self.look.theme.mascot;
        let palm = self.style.hand_size * pose.scale;
        let grip = pose.grip.clamp(0.0, 1.0);
        let back = Vec2::angled(pose.angle);
        let thumb_side = -back.rot90();
        let finger_width = palm * FINGER_WIDTH;
        let finger_length = palm * FINGER_LENGTH * (1.0 - grip);
        // A fist closes around the hot spot, so the palm moves up as the finger folds.
        let palm_center =
            pose.tip + back * (finger_length + palm * FINGER_ROOT + finger_width * 0.5);
        let finger_start = palm_center - back * (palm * FINGER_ROOT);
        let finger_end = finger_start - back * finger_length;
        let thumb =
            palm_center + thumb_side * (palm * THUMB_PLACE.0) - back * (palm * THUMB_PLACE.1);
        let cuff_start = palm_center + back * (palm * CUFF.2);
        let cuff_end = cuff_start + back * (palm * CUFF.0);
        let cuff_width = palm * CUFF.1;
        let band = cuff_start + back * (palm * CUFF_BAND);
        let knuckle_reach = palm * (KNUCKLE_REACH.0 - KNUCKLE_REACH.1 * grip);
        let knuckles = KNUCKLES.map(|degrees| {
            let toward = pose.angle + std::f32::consts::PI + degrees.to_radians();
            palm_center + Vec2::angled(toward) * knuckle_reach
        });
        let rim = self.style.hand_outline;
        let limb = look::color(mascot.limb).gamma_multiply(fade);
        let body = look::color(mascot.body).gamma_multiply(fade);
        let shine = look::color(mascot.limb_light).gamma_multiply(fade * SHINE_OPACITY);
        let spark = self.spark().gamma_multiply(fade);
        let pointing = finger_length > f32::EPSILON;

        self.capsule(cuff_start, cuff_end, cuff_width + rim * 2.0, outline);
        self.painter.circle_filled(palm_center, palm + rim, outline);
        self.painter
            .circle_filled(thumb, palm * THUMB_SIZE + rim, outline);
        for knuckle in knuckles {
            self.painter
                .circle_filled(knuckle, palm * KNUCKLE_SIZE + rim, outline);
        }
        if pointing {
            self.capsule(finger_start, finger_end, finger_width + rim * 2.0, outline);
        }

        self.capsule(cuff_start, cuff_end, cuff_width, body);
        self.painter.line_segment(
            [
                band + thumb_side * (cuff_width * 0.5),
                band - thumb_side * (cuff_width * 0.5),
            ],
            Stroke::new(rim, spark),
        );
        self.painter.circle_filled(palm_center, palm, limb);
        self.painter.circle_filled(thumb, palm * THUMB_SIZE, limb);
        for knuckle in knuckles {
            self.painter
                .circle_filled(knuckle, palm * KNUCKLE_SIZE, limb);
        }
        if pointing {
            self.capsule(finger_start, finger_end, finger_width, limb);
            self.painter
                .circle_filled(finger_end, finger_width * FINGERTIP_SIZE, spark);
        }
        self.painter.circle_filled(
            palm_center - back * (palm * SHINE.1) + thumb_side * (palm * SHINE.1),
            palm * SHINE.0,
            shine,
        );
    }

    /// A thick line with round ends.
    fn capsule(&self, from: Pos2, to: Pos2, width: f32, color: Color32) {
        self.painter
            .line_segment([from, to], Stroke::new(width, color));
        self.painter.circle_filled(from, width * 0.5, color);
        self.painter.circle_filled(to, width * 0.5, color);
    }

    fn ripple(&self, at: (i32, i32), count: u32, progress: f32) {
        let center = self.point(at);
        let inner = self.style.ring_radius;
        for index in 0..count.max(1) {
            let local = progress - index as f32 * RIPPLE_STAGGER;
            if !(0.0..1.0).contains(&local) {
                continue;
            }
            let grown = if self.look.reduce_motion {
                0.0
            } else {
                egui::emath::easing::cubic_out(local)
            };
            let radius = inner + (self.style.ripple_radius - inner) * grown;
            let fade = 1.0 - local;
            self.painter.circle_stroke(
                center,
                radius,
                Stroke::new(self.style.ring_width, self.spark().gamma_multiply(fade)),
            );
        }
    }

    fn trail(&self, from: (i32, i32), to: (i32, i32), opacity: f32) {
        let (start, end) = (self.point(from), self.point(to));
        let stroke = Stroke::new(self.style.ring_width, self.spark().gamma_multiply(opacity));
        self.painter.line_segment([start, end], stroke);
        self.painter
            .circle_filled(start, self.style.ring_width * 1.5, stroke.color);
        self.painter.arrow(
            end - (end - start).normalized() * self.style.ring_radius,
            (end - start).normalized() * self.style.ring_radius,
            stroke,
        );
    }

    fn scroll(&self, at: (i32, i32), down: i32, opacity: f32) {
        let center = self.point(at);
        let direction = if down > 0 { 1.0 } else { -1.0 };
        let size = self.style.ring_radius * CHEVRON_SIZE;
        let stroke = Stroke::new(self.style.ring_width, self.spark().gamma_multiply(opacity));
        for step in 1..=2 {
            let tip = center
                + Vec2::new(
                    0.0,
                    direction * (self.style.ring_radius + size * step as f32),
                );
            let back = tip - Vec2::new(0.0, direction * size);
            self.painter.add(Shape::line(
                vec![
                    back - Vec2::new(size, 0.0),
                    tip,
                    back + Vec2::new(size, 0.0),
                ],
                stroke,
            ));
        }
    }

    fn boxed(&self, boxed: &Boxed) {
        let rect = Rect::from_two_pos(self.point(boxed.top_left), self.point(boxed.bottom_right))
            .expand(self.style.box_padding);
        let corner = look::radius(self.look.theme.radius.control);
        let accent = self.accent();
        self.painter.rect_filled(
            rect,
            corner,
            accent.gamma_multiply(self.style.box_fill * boxed.opacity),
        );
        self.painter.rect_stroke(
            rect,
            corner,
            Stroke::new(self.style.box_width, accent.gamma_multiply(boxed.opacity)),
            StrokeKind::Outside,
        );
        if !boxed.label.is_empty() {
            let above = rect.left_top() - Vec2::new(0.0, self.style.label_gap);
            self.pill(above, &boxed.label, boxed.opacity, true);
        }
    }

    /** A label pill. Plain labels sit below-right of `at` on the raised surface;
    box labels sit above `at` in the accent color, dropping below when there is
    no room above. Both stay on screen. */
    fn pill(&self, at: Pos2, text: &str, opacity: f32, on_accent: bool) {
        let theme = &self.look.theme;
        let palette = &theme.palette;
        let (fill, ink) = if on_accent {
            (palette.accent, palette.accent_ink)
        } else {
            (palette.surface_raised, palette.ink)
        };
        let galley = self.painter.layout(
            text.to_owned(),
            FontId::proportional(theme.type_scale.small),
            look::color(ink).gamma_multiply(opacity),
            self.style.label_max_width,
        );
        let padding = Vec2::new(theme.spacing.normal, theme.spacing.tight * 0.5);
        let size = galley.size() + padding * 2.0;
        let anchor = if on_accent {
            Align2::LEFT_BOTTOM
        } else {
            Align2::LEFT_TOP
        };
        let screen = self.painter.clip_rect();
        let mut rect = anchor.anchor_size(at, size);
        if rect.top() < screen.top() {
            rect = rect.translate(Vec2::new(0.0, screen.top() - rect.top()));
        }
        rect = rect.translate(Vec2::new(
            (screen.right() - rect.right()).min(0.0) + (screen.left() - rect.left()).max(0.0),
            (screen.bottom() - rect.bottom()).min(0.0),
        ));
        let corner = look::radius(theme.radius.pill);
        self.painter
            .rect_filled(rect, corner, look::color(fill).gamma_multiply(opacity));
        self.painter.rect_stroke(
            rect,
            corner,
            Stroke::new(1.0, look::color(palette.outline).gamma_multiply(opacity)),
            StrokeKind::Inside,
        );
        self.painter
            .galley(rect.min + padding, galley, look::color(ink));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn timing() -> Timing {
        Timing {
            ripple: 0.5,
            trail: 1.0,
            linger: 1.0,
            highlight: 4.0,
            fade_in: 0.1,
            fade_out: 0.5,
        }
    }

    fn shown(mark: Mark, stage: MarkStage, at: Instant) -> ShownMark {
        ShownMark { mark, stage, at }
    }

    fn running() -> RunState {
        RunState {
            running: true,
            waiting: false,
            ended_at: None,
        }
    }

    #[test]
    fn nothing_to_draw_without_marks() {
        let scene = scene(&[], running(), &timing(), Instant::now());
        assert!(scene.is_empty());
        assert_eq!(scene.anchor, None);
    }

    #[test]
    fn a_click_moves_the_pointer_and_ripples_then_the_ripple_ends() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Click {
                at: (100, 200),
                count: 1,
            },
            MarkStage::Doing,
            start,
        )];
        let early = scene(
            &marks,
            running(),
            &timing(),
            start + Duration::from_millis(100),
        );
        assert_eq!(early.pointer.as_ref().map(|p| p.target), Some((100, 200)));
        assert!(matches!(early.effects[..], [Effect::Ripple { .. }]));
        assert_eq!(early.anchor, Some((100, 200)));
        let later = scene(&marks, running(), &timing(), start + Duration::from_secs(2));
        assert!(later.effects.is_empty());
        assert!(
            later.pointer.is_some(),
            "the pointer rests while the run goes on"
        );
    }

    #[test]
    fn the_pointer_fades_after_the_run_ends() {
        let start = Instant::now();
        let marks = [shown(Mark::Point((5, 5)), MarkStage::Doing, start)];
        let ended = RunState {
            running: false,
            waiting: false,
            ended_at: Some(start + Duration::from_secs(3)),
        };
        let fading = scene(
            &marks,
            ended,
            &timing(),
            start + Duration::from_millis(3500),
        );
        let opacity = fading.pointer.map(|p| p.opacity).unwrap_or_default();
        assert!(opacity > 0.0 && opacity < 1.0);
        let gone = scene(&marks, ended, &timing(), start + Duration::from_secs(5));
        assert!(gone.is_empty());
    }

    #[test]
    fn a_planned_call_shows_a_waiting_pointer_only_while_asking() {
        let start = Instant::now();
        let marks = [shown(Mark::Point((9, 9)), MarkStage::Planned, start)];
        let asking = RunState {
            waiting: true,
            ..running()
        };
        let scene_asking = scene(&marks, asking, &timing(), start);
        assert!(scene_asking.pointer.is_some_and(|p| p.waiting));
        let answered = scene(&marks, running(), &timing(), start);
        assert!(answered.pointer.is_some_and(|p| !p.waiting));
        assert!(answered.effects.is_empty(), "nothing happened yet");
    }

    #[test]
    fn a_box_fades_in_stays_and_fades_out() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Area {
                top_left: (10, 10),
                bottom_right: (50, 30),
                label: "Save".into(),
            },
            MarkStage::Doing,
            start,
        )];
        let opacity_at = |millis: u64| {
            scene(
                &marks,
                running(),
                &timing(),
                start + Duration::from_millis(millis),
            )
            .boxes
            .first()
            .map_or(0.0, |boxed| boxed.opacity)
        };
        assert!(opacity_at(20) < 1.0);
        assert!((opacity_at(2000) - 1.0).abs() < f32::EPSILON);
        assert!(opacity_at(3800) < 1.0);
        assert_eq!(opacity_at(4100), 0.0);
        assert!(scene(&marks, running(), &timing(), start).pointer.is_none());
    }

    #[test]
    fn a_click_presses_the_hand_then_lets_go() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Click {
                at: (40, 40),
                count: 1,
            },
            MarkStage::Doing,
            start,
        )];
        let press_at = |millis: u64| {
            scene(
                &marks,
                running(),
                &timing(),
                start + Duration::from_millis(millis),
            )
            .pointer
            .map_or(0.0, |pointer| pointer.press)
        };
        let deepest = press_at(87);
        assert!(deepest > 0.9, "the press peaks halfway, got {deepest}");
        assert!(press_at(10) < deepest);
        assert_eq!(
            press_at(400),
            0.0,
            "the hand lets go before the ripple ends"
        );
    }

    #[test]
    fn a_drag_closes_the_hand_and_it_opens_as_the_trail_fades() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Drag {
                from: (0, 0),
                to: (90, 90),
            },
            MarkStage::Doing,
            start,
        )];
        let grip_at = |millis: u64| {
            scene(
                &marks,
                running(),
                &timing(),
                start + Duration::from_millis(millis),
            )
            .pointer
            .map_or(0.0, |pointer| pointer.grip)
        };
        assert!(grip_at(0) > 0.99);
        assert!(grip_at(500) < grip_at(100));
        assert_eq!(grip_at(1500), 0.0);
    }

    #[test]
    fn a_planned_click_neither_presses_nor_grips() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Click {
                at: (3, 3),
                count: 1,
            },
            MarkStage::Planned,
            start,
        )];
        let pointer = scene(
            &marks,
            running(),
            &timing(),
            start + Duration::from_millis(80),
        )
        .pointer
        .expect("the pointer shows where it will click");
        assert_eq!((pointer.press, pointer.grip), (0.0, 0.0));
    }

    #[test]
    fn a_double_click_ripples_twice() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Click {
                at: (1, 1),
                count: 2,
            },
            MarkStage::Doing,
            start,
        )];
        let past_first = start + Duration::from_millis(560);
        let scene = scene(&marks, running(), &timing(), past_first);
        assert!(
            matches!(scene.effects[..], [Effect::Ripple { count: 2, .. }]),
            "the second ripple is still running"
        );
    }
}
