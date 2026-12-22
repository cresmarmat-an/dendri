/*!
    Dendri's pointer layer: a clear window over the display Dendri is working on
    that shows a small Dendri, sent out from Dendri at the screen edge when a
    task starts, flying to where it points (the tip of its hand is the exact spot)
    and back home when the task ends, the ripple of each click, drag and scroll trails,
    and labeled boxes around what it points out. Clicks pass through it, it never
    takes focus, and it is left out of screenshots, so neither the user nor the
    model is ever blocked by it.

    The window exists only while there is something to show. It is created
    small, made a click-through layer, and only then moved over the display, so
    it never catches a click or shows a frame on the way.
*/

use std::time::Instant;

use dendri_agent::{Mark, MarkStage, Sketch};
use dendri_core::theme::PointerStyle;
use dendri_desktop::ScreenRect;
use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, ViewportBuilder,
    ViewportId, WindowLevel,
};

use crate::look::{self, Look};
use crate::paint;
use crate::state::{Conversation, ShownMark, StepState};
use crate::ui_settings::{Ink, POINTER_SPEED_RANGE};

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
/// A click presses Dendri down onto its bead for this share of its ripple.
const PRESS_SHARE: f32 = 0.35;
/// After a click Dendri hops with a burst of sparkles for this long.
const HOP_SECONDS: f32 = 0.9;
/// Within this many physical pixels the small Dendri counts as there.
const ARRIVE_PIXELS: f32 = 1.5;
/// How sharply it slows down as it nears a spot, per second.
const SLOW_DOWN_RATE: f32 = 9.0;
/// Slowest it ever walks, in points per second, so it always gets there.
const SLOWEST_WALK: f32 = 80.0;
/// How quickly it starts and stops walking, per second.
const WALK_BLEND_RATE: f32 = 10.0;
/// Longest frame step the walk takes, so a stall never makes it jump.
const LONGEST_STEP: f32 = 0.1;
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

/// What the small Dendri does with its hand when it gets there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Pushes down, once per click.
    Press,
    /// Grabs and holds on, as for a drag.
    Hold,
    /// Only goes there, as for a scroll or a move.
    Visit,
}

/// Dendri's own pointer: where the small Dendri walks to and what it does there.
#[derive(Debug, Clone, PartialEq)]
pub struct PointerState {
    /// Where it walks to now, in physical pixels.
    pub target: (i32, i32),
    /// The tool call this belongs to.
    pub call: u64,
    pub stage: MarkStage,
    pub act: Act,
    /// Seconds since the action itself happened, once it has.
    pub doing_for: Option<f32>,
    pub waiting: bool,
    pub opacity: f32,
    /// The run is over and the small Dendri is walking home.
    pub returning: bool,
}

/// How the small Dendri's body moves at one moment of an action.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Motion {
    pub press: f32,
    pub hold: f32,
    /// Seconds into the hop after a click.
    pub hop: Option<f32>,
    /** The hand is down on the spot, so the action may happen now. The app passes
    this to the executor, which holds each action until it hears it. */
    pub reached: bool,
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
    pub sketch: Sketch,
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
    /** Where Dendri sits at the screen edge, in physical pixels. The small
    Dendri leaves from here and flies back here once the run ends. */
    pub home: Option<(i32, i32)>,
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

/** How the small Dendri moves, from where it is in an action. `arrived_for` is
how long it has stood on its current target, if it is there yet. */
pub fn motion(
    pointer: &PointerState,
    arrived_for: Option<f32>,
    timing: &Timing,
    press_in: f32,
) -> Motion {
    let Some(here) = arrived_for.filter(|_| !pointer.returning) else {
        // A drag keeps its grip all the way along its trail.
        let holding = pointer.act == Act::Hold && pointer.stage == MarkStage::Doing;
        return Motion {
            hold: if holding { 1.0 } else { 0.0 },
            ..Motion::default()
        };
    };
    let release = timing.ripple * PRESS_SHARE;
    let ease = |share: f32| egui::emath::easing::cubic_out(share.clamp(0.0, 1.0));
    match pointer.stage {
        MarkStage::Planned if pointer.waiting => Motion::default(),
        MarkStage::Planned => {
            let share = if press_in > 0.0 { here / press_in } else { 1.0 };
            let down = ease(share);
            Motion {
                press: if pointer.act == Act::Press { down } else { 0.0 },
                hold: if pointer.act == Act::Hold { down } else { 0.0 },
                hop: None,
                reached: share >= 1.0,
            }
        }
        MarkStage::Doing => {
            let since = pointer.doing_for.unwrap_or(here).min(here);
            let letting_go = 1.0 - ease(since / release.max(f32::EPSILON));
            match pointer.act {
                Act::Press => Motion {
                    press: letting_go,
                    hop: (since >= release && since < release + HOP_SECONDS)
                        .then_some(since - release),
                    ..Motion::default()
                },
                // A drag lets go once it reaches its end.
                Act::Hold => Motion {
                    hold: letting_go,
                    ..Motion::default()
                },
                Act::Visit => Motion::default(),
            }
        }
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
            let home = run.home.filter(|_| !run.running);
            // Before acting it walks to where the action starts, such as a drag's first point.
            let spot = match shown.stage {
                MarkStage::Planned => shown.mark.start().unwrap_or(target),
                MarkStage::Doing => target,
            };
            scene.pointer = Some(PointerState {
                target: home.unwrap_or(spot),
                call: shown.call,
                stage: shown.stage,
                act: match shown.mark {
                    Mark::Click { .. } => Act::Press,
                    Mark::Drag { .. } => Act::Hold,
                    _ => Act::Visit,
                },
                doing_for: (shown.stage == MarkStage::Doing).then(|| seconds_since(now, shown.at)),
                waiting: run.waiting && is_newest && shown.stage == MarkStage::Planned,
                opacity,
                returning: home.is_some(),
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
                sketch,
            } => {
                let opacity = life_opacity(age, timing.highlight, timing);
                if opacity > 0.0 {
                    scene.boxes.push(Boxed {
                        top_left: *top_left,
                        bottom_right: *bottom_right,
                        label: label.clone(),
                        sketch: *sketch,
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
    /// Multiplies how fast the small Dendri walks; 1.0 is the theme's pace.
    pub pointer_speed: f32,
    pub ink: Ink,
    /// Where Dendri sits at the screen edge, in physical pixels.
    pub home: Option<(i32, i32)>,
}

/// Which target the small Dendri arrived at, so a new one restarts the clock.
type ArrivalKey = (u64, MarkStage, bool, (i32, i32));

/// Where the small Dendri is on screen and how it is walking, in physical pixels.
#[derive(Debug, Default)]
struct Walker {
    at: Option<Pos2>,
    /// Stride in radians; each half turn is a step.
    stride: f32,
    /// 0..=1, how much it is walking rather than standing.
    walking: f32,
    heading: Vec2,
    last_frame: Option<Instant>,
    arrived: Option<(ArrivalKey, Instant)>,
}

/// How the walk is paced, in physical pixels.
#[derive(Debug, Clone, Copy)]
struct Pace {
    speed: f32,
    slowest: f32,
    max_seconds: f32,
    step: f32,
}

impl Walker {
    /** Walks toward `target` for the time since the last frame and says how long
    it has stood there, if it has arrived. A walker not out yet starts at `from`. */
    fn step(
        &mut self,
        target: Pos2,
        key: ArrivalKey,
        from: Option<Pos2>,
        pace: Pace,
        now: Instant,
    ) -> Option<f32> {
        let dt = self
            .last_frame
            .map_or(0.0, |last| seconds_since(now, last))
            .min(LONGEST_STEP);
        self.last_frame = Some(now);
        let at = *self.at.get_or_insert(from.unwrap_or(target));
        let gap = target - at;
        let distance = gap.length();
        let moving = distance > ARRIVE_PIXELS;
        if moving {
            let hurry = pace.speed.max(distance / pace.max_seconds.max(0.05));
            let speed = hurry.min(distance * SLOW_DOWN_RATE).max(pace.slowest);
            let travelled = (speed * dt).min(distance);
            self.at = Some(at + gap / distance * travelled);
            self.stride += travelled / pace.step.max(1.0) * std::f32::consts::PI;
            self.heading = gap / distance;
            self.arrived = None;
        } else {
            self.at = Some(target);
        }
        let blend = (WALK_BLEND_RATE * dt).min(1.0);
        let wanted = if moving { 1.0 } else { 0.0 };
        self.walking += (wanted - self.walking) * blend;
        if moving {
            return None;
        }
        match self.arrived {
            Some((seen, since)) if seen == key => Some(seconds_since(now, since)),
            _ => {
                self.arrived = Some((key, now));
                Some(0.0)
            }
        }
    }

    /// Sends the walker home: the next one starts from where Dendri sits.
    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default)]
pub struct PointerLayer {
    /// The display the layer covers, in physical pixels.
    area: Option<ScreenRect>,
    pub open: bool,
    walker: Walker,
}

impl PointerLayer {
    fn id() -> ViewportId {
        ViewportId::from_hash_of("dendri-pointer-layer")
    }

    /** Shows the layer while there is something to draw; closes it otherwise.
    Answers the call whose spot the small Dendri has reached and is pressing
    on, so its action can happen now. */
    pub fn show(&mut self, ctx: &egui::Context, view: LayerView<'_>) -> Option<u64> {
        self.open = false;
        // Only Windows has a layer that clicks pass through without blanking it.
        if !cfg!(windows) || !view.enabled {
            self.walker.reset();
            return None;
        }
        let timing = Timing::new(&view.look.theme.pointer, view.look, view.highlight_secs);
        let conversation = view.conversation;
        let run = RunState {
            running: conversation.is_running(),
            waiting: conversation.approval.is_some(),
            ended_at: conversation.outcome.as_ref().map(|(_, at)| *at),
            home: view.home,
        };
        let now = Instant::now();
        let scene = scene(&conversation.marks, run, &timing, now);
        let style = &view.look.theme.pointer;
        let walk = scene.pointer.as_ref().map(|pointer| {
            let to_pixels = |(x, y): (i32, i32)| Pos2::new(x as f32, y as f32);
            let pixels = ctx.pixels_per_point();
            let quick = view
                .pointer_speed
                .clamp(*POINTER_SPEED_RANGE.start(), *POINTER_SPEED_RANGE.end());
            let pace = Pace {
                speed: style.walk_speed * pixels * quick,
                slowest: SLOWEST_WALK * pixels * quick,
                max_seconds: style.walk_max_seconds / quick,
                step: style.step_points * pixels,
            };
            // A small Dendri not out yet leaves from home, so Dendri is seen sending it.
            let from = view.home.map(to_pixels);
            let key = (pointer.call, pointer.stage, pointer.waiting, pointer.target);
            let here = if view.look.reduce_motion {
                self.walker.at = Some(to_pixels(pointer.target));
                Some(style.press_in_seconds)
            } else {
                self.walker
                    .step(to_pixels(pointer.target), key, from, pace, now)
            };
            motion(pointer, here, &timing, style.press_in_seconds)
        });
        if scene.pointer.is_none() {
            self.walker.reset();
        }
        let reached = scene
            .pointer
            .as_ref()
            .zip(walk)
            .filter(|(_, motion)| motion.reached)
            .map(|(pointer, _)| pointer.call);
        let Some(anchor) = scene.anchor.filter(|_| !scene.is_empty()) else {
            self.area = None;
            return reached;
        };
        let Some(area) = self.area_for(anchor) else {
            return reached;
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
        let ink = view.ink;
        let figure = Figure {
            at: self.walker.at,
            walking: self.walker.walking,
            stride: self.walker.stride,
            heading: self.walker.heading,
            motion: walk.unwrap_or_default(),
        };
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
                figure,
                ink,
            };
            canvas.draw(&ctx, &scene, label.as_deref());
        });
        reached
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

/// Draws a scene on the layer, mapping screen pixels to the layer's points.
struct Canvas<'a> {
    painter: &'a Painter,
    look: &'a Look,
    style: &'a PointerStyle,
    area: ScreenRect,
    pixels_per_point: f32,
    figure: Figure,
    ink: Ink,
}

/// The small Dendri this frame: where it stands, how it walks and what its hand does.
#[derive(Debug, Clone, Copy)]
struct Figure {
    /// Physical pixels; `None` before it has a spot.
    at: Option<Pos2>,
    walking: f32,
    stride: f32,
    heading: Vec2,
    motion: Motion,
}

impl Canvas<'_> {
    fn point(&self, (x, y): (i32, i32)) -> Pos2 {
        self.point_at(Pos2::new(x as f32, y as f32))
    }

    /// A physical screen position as a point on the layer.
    fn point_at(&self, at: Pos2) -> Pos2 {
        let scale = self.pixels_per_point.max(f32::EPSILON);
        Pos2::new(
            (at.x - self.area.x as f32) / scale,
            (at.y - self.area.y as f32) / scale,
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

    /** The small Dendri walks to its target and does the action with its hand,
    with the step it is on beside it. */
    fn pointer(&self, ctx: &egui::Context, pointer: &PointerState, label: Option<&str>) {
        let figure = self.figure;
        let Some(at) = figure.at else {
            return;
        };
        let tip = self.point_at(at);
        let fade = pointer.opacity;
        let clock = self.look.clock(ctx);
        let still = self.look.reduce_motion;
        let palette = dendri_mascot::theme::palette(&self.look.theme.mascot);
        let motion = figure.motion;
        let mut glow_radius = self.style.glow_radius;
        if pointer.waiting {
            let breath = 0.5 + 0.5 * (clock * WAITING_PULSE_HZ * std::f32::consts::TAU).sin();
            glow_radius *= 1.0 + WAITING_PULSE_GROWTH * breath;
        }
        let resting = motion.press == 0.0 && motion.hold == 0.0 && figure.walking < 0.05;
        let bob = if still || !resting {
            0.0
        } else {
            self.style.bob_points * (clock * self.style.bob_hz * std::f32::consts::TAU).sin()
        };
        // It leans into its walk, and stands tilted toward the spot while it works there.
        let lean = if still {
            0.0
        } else {
            (figure.heading.x * figure.walking * self.style.tilt_per_point * 60.0)
                .clamp(-self.style.tilt_degrees, self.style.tilt_degrees)
        };
        let tilt = self.style.figure_tilt_degrees * (1.0 - figure.walking);
        let tip = tip + Vec2::new(0.0, bob);
        paint::glow(
            self.painter,
            tip,
            glow_radius,
            look::color(self.look.theme.palette.glow).gamma_multiply(fade),
        );
        /* Dendri waits for a yes with its listening rings, hops with sparkles
        after a click, walks with an easy face and otherwise works away with its
        free arm while it looks where it is heading. */
        let (mood, mood_age) = match (pointer.waiting, motion.hop) {
            _ if pointer.returning => (dendri_mascot::Mood::Idle, 10.0),
            (true, _) => (dendri_mascot::Mood::Listening, 10.0),
            (false, Some(since)) => (dendri_mascot::Mood::Done, since),
            _ if figure.walking > 0.5 => (dendri_mascot::Mood::Idle, 10.0),
            _ => (dendri_mascot::Mood::Working, 10.0),
        };
        let heading = if figure.heading.length() > 0.0 {
            figure.heading
        } else {
            Vec2::new(-0.4, -0.3)
        };
        let pose = dendri_mascot::Pose {
            mood,
            time: if still { 0.0 } else { clock },
            mood_age: if still { 10.0 } else { mood_age },
            look: dendri_mascot::Point::new(heading.x, heading.y),
            press: motion.press,
            hold: motion.hold,
            walk: if still { 0.0 } else { figure.walking },
            stride: figure.stride,
            ..dendri_mascot::Pose::still(mood)
        };
        let placement = paint::Placement {
            origin: tip,
            scale: self.style.figure_size / dendri_mascot::POINTER_UNITS,
            turn: (lean + tilt).to_radians(),
            opacity: fade,
        };
        paint::vector(
            self.painter,
            &dendri_mascot::draw_pointer(&pose, &palette),
            &placement,
        );
        if let Some(text) = label.filter(|text| !text.trim().is_empty()) {
            // The small Dendri hangs below and right of its hand, so the label goes past it.
            let offset = Vec2::splat(self.style.figure_size * 1.1 + self.style.label_gap);
            self.pill(tip + offset, text, fade, false);
        }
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

    /// The color of drawn lines, the user's own or the accent.
    fn line_color(&self) -> Color32 {
        self.ink
            .line
            .map_or_else(|| self.accent(), |[r, g, b]| Color32::from_rgb(r, g, b))
    }

    fn boxed(&self, boxed: &Boxed) {
        let (start, end) = (self.point(boxed.top_left), self.point(boxed.bottom_right));
        let line = self.line_color();
        let stroke = Stroke::new(self.style.box_width, line.gamma_multiply(boxed.opacity));
        let fill = line.gamma_multiply(self.style.box_fill * boxed.opacity);
        let rect = Rect::from_two_pos(start, end).expand(self.style.box_padding);
        let label_at = match boxed.sketch {
            Sketch::Box => {
                let corner = look::radius(self.look.theme.radius.control);
                self.painter.rect_filled(rect, corner, fill);
                self.painter
                    .rect_stroke(rect, corner, stroke, StrokeKind::Outside);
                rect.left_top() - Vec2::new(0.0, self.style.label_gap)
            }
            Sketch::Circle => {
                // A circle hugs the corners of what it surrounds, as one drawn by hand would.
                let radius = rect.size() * 0.5 * std::f32::consts::SQRT_2;
                self.painter
                    .add(Shape::ellipse_filled(rect.center(), radius, fill));
                self.painter
                    .add(Shape::ellipse_stroke(rect.center(), radius, stroke));
                rect.center() - Vec2::new(radius.x * 0.5, radius.y + self.style.label_gap)
            }
            Sketch::Arrow => {
                let along = end - start;
                if along.length() > f32::EPSILON {
                    self.painter.arrow(start, along, stroke);
                }
                self.painter
                    .circle_filled(start, self.style.box_width * 1.5, stroke.color);
                start - Vec2::new(0.0, self.style.label_gap)
            }
            Sketch::Note => start,
        };
        if !boxed.label.is_empty() {
            self.pill(label_at, &boxed.label, boxed.opacity, true);
        }
    }

    /** A label pill. Plain labels sit below-right of `at` on the raised surface;
    box labels sit above `at` in the accent color, dropping below when there is
    no room above. Both stay on screen. */
    fn pill(&self, at: Pos2, text: &str, opacity: f32, on_accent: bool) {
        let theme = &self.look.theme;
        let palette = &theme.palette;
        let custom = |chosen: Option<[u8; 3]>, theme: Color32| {
            chosen.map_or(theme, |[r, g, b]| Color32::from_rgb(r, g, b))
        };
        let (fill, ink) = if on_accent {
            (
                custom(self.ink.background, look::color(palette.accent)),
                custom(self.ink.text, look::color(palette.accent_ink)),
            )
        } else {
            (
                look::color(palette.surface_raised),
                look::color(palette.ink),
            )
        };
        let galley = self.painter.layout(
            text.to_owned(),
            FontId::proportional(theme.type_scale.small),
            ink.gamma_multiply(opacity),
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
            .rect_filled(rect, corner, fill.gamma_multiply(opacity));
        self.painter.rect_stroke(
            rect,
            corner,
            Stroke::new(1.0, look::color(palette.outline).gamma_multiply(opacity)),
            StrokeKind::Inside,
        );
        self.painter.galley(rect.min + padding, galley, ink);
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
        ShownMark {
            mark,
            stage,
            at,
            call: 1,
        }
    }

    fn running() -> RunState {
        RunState {
            running: true,
            waiting: false,
            ended_at: None,
            home: None,
        }
    }

    #[test]
    fn the_small_dendri_flies_home_when_the_run_ends() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Click {
                at: (100, 200),
                count: 1,
            },
            MarkStage::Doing,
            start,
        )];
        let home = Some((1880, 640));
        let working = RunState { home, ..running() };
        let out = scene(&marks, working, &timing(), start).pointer.unwrap();
        assert_eq!(out.target, (100, 200));
        assert!(!out.returning);
        let ended = RunState {
            running: false,
            waiting: false,
            ended_at: Some(start + Duration::from_secs(1)),
            home,
        };
        let back = scene(&marks, ended, &timing(), start + Duration::from_secs(1))
            .pointer
            .unwrap();
        assert_eq!(back.target, (1880, 640));
        assert!(back.returning);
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
            home: None,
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
                sketch: Sketch::Box,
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

    const PRESS_IN: f32 = 0.14;

    fn pointer(act: Act, stage: MarkStage, doing_for: Option<f32>) -> PointerState {
        PointerState {
            target: (40, 40),
            call: 7,
            stage,
            act,
            doing_for,
            waiting: false,
            opacity: 1.0,
            returning: false,
        }
    }

    #[test]
    fn nothing_happens_until_dendri_gets_there() {
        let walking = motion(
            &pointer(Act::Press, MarkStage::Planned, None),
            None,
            &timing(),
            PRESS_IN,
        );
        assert_eq!(walking, Motion::default());
        assert!(!walking.reached, "the click waits for the walk");
    }

    #[test]
    fn the_click_happens_as_the_hand_reaches_the_bottom() {
        let planned = pointer(Act::Press, MarkStage::Planned, None);
        let halfway = motion(&planned, Some(PRESS_IN / 2.0), &timing(), PRESS_IN);
        assert!(halfway.press > 0.0 && halfway.press < 1.0);
        assert!(!halfway.reached);
        let bottom = motion(&planned, Some(PRESS_IN), &timing(), PRESS_IN);
        assert!(bottom.press > 0.99);
        assert!(bottom.reached, "the executor may click now");
        assert_eq!(bottom.hold, 0.0);
    }

    #[test]
    fn after_the_click_the_hand_comes_up_and_dendri_hops() {
        let release = timing().ripple * PRESS_SHARE;
        let at = |since: f32| {
            motion(
                &pointer(Act::Press, MarkStage::Doing, Some(since)),
                Some(since),
                &timing(),
                PRESS_IN,
            )
        };
        assert!(at(0.0).press > 0.99, "still down the moment it clicks");
        assert!(at(release / 2.0).press < at(0.0).press);
        assert_eq!(at(release + 0.01).press, 0.0);
        assert_eq!(at(release / 2.0).hop, None);
        assert!(at(release + 0.1).hop.is_some());
        assert_eq!(at(release + HOP_SECONDS + 0.1).hop, None);
    }

    #[test]
    fn a_drag_grips_first_holds_along_the_way_and_lets_go_at_the_end() {
        let planned = pointer(Act::Hold, MarkStage::Planned, None);
        let gripped = motion(&planned, Some(PRESS_IN), &timing(), PRESS_IN);
        assert!(gripped.hold > 0.99 && gripped.reached);
        assert_eq!(gripped.press, 0.0);
        let dragging = pointer(Act::Hold, MarkStage::Doing, Some(0.2));
        assert_eq!(motion(&dragging, None, &timing(), PRESS_IN).hold, 1.0);
        let landed = motion(&dragging, Some(1.0), &timing(), PRESS_IN);
        assert_eq!(landed.hold, 0.0, "it lets go once it reaches the end");
    }

    #[test]
    fn waiting_for_a_yes_holds_the_press() {
        let asking = PointerState {
            waiting: true,
            ..pointer(Act::Press, MarkStage::Planned, None)
        };
        let standing = motion(&asking, Some(5.0), &timing(), PRESS_IN);
        assert_eq!(standing, Motion::default());
    }

    #[test]
    fn a_planned_drag_walks_to_where_it_starts() {
        let start = Instant::now();
        let marks = [shown(
            Mark::Drag {
                from: (10, 10),
                to: (90, 90),
            },
            MarkStage::Planned,
            start,
        )];
        let planned = scene(&marks, running(), &timing(), start).pointer.unwrap();
        assert_eq!(planned.target, (10, 10));
        assert_eq!(planned.act, Act::Hold);
        let doing = [shown(
            Mark::Drag {
                from: (10, 10),
                to: (90, 90),
            },
            MarkStage::Doing,
            start,
        )];
        let dragging = scene(&doing, running(), &timing(), start).pointer.unwrap();
        assert_eq!(dragging.target, (90, 90));
    }

    #[test]
    fn the_walker_gets_there_and_counts_from_arrival() {
        let pace = Pace {
            speed: 900.0,
            slowest: 80.0,
            max_seconds: 0.9,
            step: 26.0,
        };
        let mut walker = Walker::default();
        let start = Instant::now();
        let target = Pos2::new(800.0, 300.0);
        let key = (1, MarkStage::Planned, false, (800, 300));
        let mut here = None;
        for frame in 0..200 {
            let now = start + Duration::from_millis(frame * 16);
            here = walker.step(target, key, Some(Pos2::new(0.0, 0.0)), pace, now);
            if here.is_some() {
                assert!(frame * 16 <= 1600, "the walk took too long");
                break;
            }
        }
        assert_eq!(here, Some(0.0));
        assert_eq!(walker.at, Some(target));
        assert!(walker.stride > 0.0, "it took steps");
        let later = walker.step(target, key, None, pace, start + Duration::from_secs(5));
        assert!(later.is_some_and(|seconds| seconds > 0.0));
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
