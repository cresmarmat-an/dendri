/*!
    The mascot window: Dendri sits at a screen edge, separate from your cursor.
    It tucks into the edge when unused, slides out on hover or while working,
    opens the prompt bar on click and can be dragged to either side.
*/

use std::path::PathBuf;
use std::time::{Duration, Instant};

use dendri_agent::ControlMode;
use dendri_core::i18n::t;
use dendri_mascot::{Mood, Point, Pose};
use egui::{CursorIcon, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand};

use crate::attachments;
use crate::look::{color, Look};
use crate::paint;
use crate::state::{Conversation, Outcome};
use crate::ui_settings::{DockSide, UiSettings};
use crate::widgets;

/// Share of the window still showing when Dendri is tucked in.
const PEEK_SHOWING: f32 = 0.42;
/// Gap between Dendri and the screen edge when fully out.
const EDGE_GAP: f32 = 6.0;
/// How long Dendri celebrates a finished task or frowns at an error.
const OUTCOME_SECONDS: f32 = 2.8;
/** Frame pacing once Dendri has dozed off in the edge: its slow sway still
reads as movement at this rate, and the processor is woken ten times a second
instead of at the display's full refresh while nobody is using it. */
const RESTING_FRAME: Duration = Duration::from_millis(100);
/** Frame pacing while Dendri is out but nothing is happening, such as with the
prompt bar open and waiting: its idle loop is smooth at this rate. Every window
is drawn again on each frame, so this halves the drawing on a 60 Hz screen. */
const IDLE_FRAME: Duration = Duration::from_millis(33);
/// Speech peaks sit low on the microphone meter; this lifts them so a normal voice lights Dendri up.
const HEAR_GAIN: f32 = 2.0;
/// With reduced motion nothing loops, so a few frames a second are enough.
const STILL_FRAME: Duration = Duration::from_millis(250);
/// Below this reveal Dendri counts as fully tucked away.
const TUCKED: f32 = 0.01;
/// The mic badge's size, as a part of the window.
const MIC_BADGE: f32 = 0.26;
/// How far the mic badge's center sits in from the side facing the screen, as a part of the window.
const MIC_BADGE_INSET: f32 = 0.2;
/// How far down the window the mic badge's center sits.
const MIC_BADGE_DOWN: f32 = 0.8;
/// How far down the window the eraser's center sits, above the mic badge.
const ERASER_DOWN: f32 = 0.2;

/// What the user did to Dendri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockAction {
    TogglePrompt,
    OpenSettings,
    /// Pressed the eraser that shows while something is drawn.
    ClearDrawings,
    /// Dropped files on it.
    Attach(Vec<PathBuf>),
}

/// A new resting place after the user dragged Dendri.
pub struct Moved {
    pub side: DockSide,
    pub y: f32,
}

/// What the dock reacts to this frame.
pub struct DockView<'a> {
    pub look: &'a Look,
    pub settings: &'a UiSettings,
    pub conversation: &'a Conversation,
    pub prompt_open: bool,
    pub mode: ControlMode,
    /// Dendri is reading a reply aloud, so it comes out of the edge and talks.
    pub speaking: bool,
    /// Something Dendri drew is on the screen, so it holds an eraser to clear it.
    pub drawings: bool,
}

pub struct Dock {
    position: Option<Pos2>,
    sent: Option<Pos2>,
    /// The window size last asked of the system, so a size change resizes it.
    sent_size: Option<f32>,
    screen: Vec2,
    grab: Option<Vec2>,
    last_used: Instant,
    mood: Mood,
    /// The mood before this one, which Dendri eases out of.
    previous: Mood,
    mood_since: Instant,
    /// The middle of Dendri's body and half its width as last drawn, in its window.
    body: (Pos2, f32),
}

impl Dock {
    pub fn new(settings: &UiSettings) -> Self {
        Self {
            position: None,
            sent: None,
            sent_size: None,
            screen: Vec2::from(settings.last_screen),
            grab: None,
            last_used: Instant::now(),
            mood: Mood::Idle,
            previous: Mood::Idle,
            mood_since: Instant::now(),
            body: (Pos2::ZERO, 0.0),
        }
    }

    /// Keeps Dendri out for a while, such as after a shortcut opened the prompt bar.
    pub fn wake(&mut self) {
        self.last_used = Instant::now();
    }

    /// Size of the screen Dendri is on, in points.
    pub fn screen(&self) -> Vec2 {
        self.screen
    }

    /** Where the prompt bar lines up: Dendri's resting spot, or where it is while
    dragged. The slide in and out of the edge is left out, so the bar's window
    stays put instead of moving on every frame of it. */
    pub fn window_rect(&self, settings: &UiSettings) -> Rect {
        let size = settings.dock_window();
        let position = match (self.grab, self.position) {
            (Some(_), Some(position)) => position,
            _ => rest_position(settings, self.screen, size),
        };
        Rect::from_min_size(position, Vec2::splat(size))
    }

    /** Where the middle of Dendri's body is on the screen as last drawn, sliding
    and bobbing included, and half its width. */
    pub fn body(&self) -> (Pos2, f32) {
        let (middle, girth) = self.body;
        let window = self.sent.unwrap_or_default();
        (window + middle.to_vec2(), girth)
    }

    /** Where Dendri's hands are on the screen, in physical pixels: the small
    Dendri that points is sent out from here and comes back here. */
    pub fn home_pixels(&self, settings: &UiSettings, pixels_per_point: f32) -> (i32, i32) {
        let rect = self.window_rect(settings);
        let hands = rect.center() * pixels_per_point;
        (hands.x.round() as i32, hands.y.round() as i32)
    }

    /// The window's starting spot, before the first frame reports the screen size.
    pub fn initial_position(settings: &UiSettings) -> Pos2 {
        let screen = Vec2::from(settings.last_screen);
        rest_position(settings, screen, settings.dock_window())
    }

    /// Draws Dendri and handles clicks and drags. Runs in the dock's own window.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &DockView<'_>,
    ) -> (Option<DockAction>, Option<Moved>) {
        let ctx = ui.ctx().clone();
        let look = view.look;
        if let Some(monitor) = ctx.input(|input| input.viewport().monitor_size) {
            if monitor.x > 0.0 && monitor.y > 0.0 {
                self.screen = monitor;
            }
        }
        let size = view.settings.dock_window();
        /* Draw into the window the system actually gave us. Right after the size
        setting changes the old window is still up, and drawing at the new size
        would cut Dendri off until the resize lands. */
        let given = ui.max_rect().size().min_elem();
        let side = if given > 1.0 { given.min(size) } else { size };
        let window = Rect::from_min_size(Pos2::ZERO, Vec2::splat(side));
        let response = ui
            .interact(
                window,
                ui.scope_id().with("dendri"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);

        // Hearing the user, Dendri comes out of the edge so they can see it listen.
        let voice = &view.conversation.voice;
        let busy = view.conversation.is_running()
            || view.conversation.approval.is_some()
            || voice.is_listening()
            || voice.is_understanding();
        let offered = attachments::hovering(&ctx);
        if response.hovered()
            || offered
            || busy
            || view.speaking
            || view.prompt_open
            || self.grab.is_some()
        {
            self.last_used = Instant::now();
        }
        let peek_after = view.settings.peek_after_secs;
        let engaged = peek_after <= 0.0 || self.last_used.elapsed().as_secs_f32() < peek_after;
        let reveal = look.ease(
            &ctx,
            ui.scope_id().with("reveal"),
            engaged,
            look.theme.motion.slow,
        );

        let mut action = None;
        let dropped = attachments::dropped(&ctx);
        if !dropped.is_empty() {
            action = Some(DockAction::Attach(dropped));
        } else if response.clicked() {
            let on_eraser = view.drawings
                && response
                    .interact_pointer_pos()
                    .is_some_and(|pointer| badge_rect(view, window, ERASER_DOWN).contains(pointer));
            action = Some(if on_eraser {
                DockAction::ClearDrawings
            } else {
                DockAction::TogglePrompt
            });
        } else if response.secondary_clicked() {
            action = Some(DockAction::OpenSettings);
        }
        let moved = self.drag(&ctx, &response, view.settings, size);
        if self.grab.is_none() {
            let rest = rest_position(view.settings, self.screen, size);
            let tucked = tucked_position(view.settings.dock_side, rest, self.screen, size);
            let position = tucked + (rest - tucked) * reveal;
            self.position = Some(position);
        }
        self.send_size(&ctx, size);
        self.send_position(&ctx);

        self.paint(ui, view, window, &response, reveal);
        // Moving, listening, talking or answering gets every frame; resting Dendri gets fewer.
        let revealing = reveal > TUCKED && reveal < 1.0 - TUCKED;
        let celebrating = view
            .conversation
            .outcome
            .is_some_and(|(_, at)| at.elapsed().as_secs_f32() < OUTCOME_SECONDS);
        let lively = busy
            || offered
            || view.speaking
            || response.hovered()
            || self.grab.is_some()
            || revealing
            || celebrating;
        if look.reduce_motion {
            ctx.request_repaint_after(STILL_FRAME);
        } else if lively {
            // The display's refresh paces every frame through vsync.
            ctx.request_repaint();
        } else if reveal < TUCKED {
            ctx.request_repaint_after(RESTING_FRAME);
        } else {
            ctx.request_repaint_after(IDLE_FRAME);
        }
        (action, moved)
    }

    /// Moves the window with the pointer and reports where it was dropped.
    fn drag(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        settings: &UiSettings,
        size: f32,
    ) -> Option<Moved> {
        if response.drag_started() {
            self.grab = response
                .interact_pointer_pos()
                .map(|pointer| pointer.to_vec2());
        }
        if let (Some(grab), Some(pointer)) = (self.grab, response.interact_pointer_pos()) {
            if response.dragged() {
                let current = self
                    .position
                    .unwrap_or_else(|| rest_position(settings, self.screen, size));
                self.position = Some(current + (pointer.to_vec2() - grab));
            }
        }
        if !response.drag_stopped() {
            return None;
        }
        self.grab = None;
        let position = self.position?;
        let center = position + Vec2::splat(size / 2.0);
        let side = if center.x < self.screen.x / 2.0 {
            DockSide::Left
        } else {
            DockSide::Right
        };
        let y = (center.y / self.screen.y.max(1.0)).clamp(0.05, 0.95);
        ctx.request_repaint();
        Some(Moved { side, y })
    }

    /// Resizes the window when the mascot size setting changes, so Dendri is never cut off.
    fn send_size(&mut self, ctx: &egui::Context, size: f32) {
        let rounded = size.round();
        if self.sent_size != Some(rounded) {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::splat(rounded)));
            self.sent_size = Some(rounded);
        }
    }

    fn send_position(&mut self, ctx: &egui::Context) {
        let Some(position) = self.position else {
            return;
        };
        let rounded = Pos2::new(position.x.round(), position.y.round());
        if self.sent != Some(rounded) {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(rounded));
            self.sent = Some(rounded);
        }
    }

    fn paint(
        &mut self,
        ui: &Ui,
        view: &DockView<'_>,
        window: Rect,
        response: &egui::Response,
        reveal: f32,
    ) {
        let ctx = ui.ctx();
        let look = view.look;
        let talk = look.ease(
            ctx,
            response.id.with("talk"),
            view.speaking,
            look.theme.motion.fast,
        );
        let hear = look.glide(
            ctx,
            response.id.with("hear"),
            (view.conversation.mic_level * HEAR_GAIN)
                .clamp(0.0, 1.0)
                .sqrt(),
            look.theme.motion.fast,
        );
        let mull = look.ease(
            ctx,
            response.id.with("mull"),
            view.conversation.mulling,
            look.theme.motion.fast,
        );
        // Files held over Dendri get its attentive look, so the user sees it will take them.
        let mood = if attachments::hovering(ctx) {
            Mood::Hearing
        } else {
            mood_for(view)
        };
        if mood != self.mood {
            self.previous = self.mood;
            self.mood = mood;
            self.mood_since = Instant::now();
        }
        let hover = look.ease(
            ctx,
            response.id.with("hover"),
            response.hovered(),
            look.theme.motion.fast,
        );
        let press = look.ease(
            ctx,
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            look.theme.motion.fast * 0.5,
        );
        let gaze = match response.hover_pos() {
            Some(pointer) => {
                let offset = (pointer - window.center()) / (window.width() / 2.0);
                Point::new(offset.x.clamp(-1.0, 1.0), offset.y.clamp(-1.0, 1.0))
            }
            None => match view.settings.dock_side {
                DockSide::Left => Point::new(0.6, 0.1),
                DockSide::Right => Point::new(-0.6, 0.1),
            },
        };
        let pose = Pose {
            mood,
            previous: self.previous,
            time: look.clock(ctx),
            mood_age: if look.reduce_motion {
                10.0
            } else {
                self.mood_since.elapsed().as_secs_f32()
            },
            look: gaze,
            hover,
            press,
            // As Dendri slides into the screen edge it leans out of it to peek.
            tuck: 1.0 - reveal,
            edge: match view.settings.dock_side {
                DockSide::Left => -1.0,
                DockSide::Right => 1.0,
            },
            talk,
            hold: 0.0,
            point: 0.0,
            walk: 0.0,
            stride: 0.0,
            hear,
            mull,
        };
        let painter = ui.painter();
        let driving = view.mode == ControlMode::Autonomous && view.conversation.is_running();
        if driving {
            let pulse = 0.75 + 0.25 * (pose.time * 4.0).sin();
            paint::glow(
                painter,
                window.center(),
                window.width() * 0.5,
                color(look.theme.palette.driving).gamma_multiply(0.55 * pulse),
            );
        }
        let palette = dendri_mascot::theme::palette(&look.theme.mascot);
        let shapes = dendri_mascot::draw(&pose, &palette);
        paint::mascot(painter, window, &shapes);
        let (middle, half) = dendri_mascot::body(&pose, &palette);
        let middle = paint::mascot_point(window, middle);
        self.body = (middle, half * window.width() / dendri_mascot::DESIGN_SIZE);
        mic_badge(ui, view, window);
        eraser_badge(ui, view, window, response);
    }
}

/// Where Dendri rests when fully out.
fn rest_position(settings: &UiSettings, screen: Vec2, size: f32) -> Pos2 {
    let x = match settings.dock_side {
        DockSide::Left => EDGE_GAP,
        DockSide::Right => screen.x - size - EDGE_GAP,
    };
    let y = (settings.dock_y * screen.y - size / 2.0)
        .clamp(EDGE_GAP, (screen.y - size - EDGE_GAP).max(EDGE_GAP));
    Pos2::new(x, y)
}

/// Where Dendri waits when tucked into the edge.
fn tucked_position(side: DockSide, rest: Pos2, screen: Vec2, size: f32) -> Pos2 {
    let x = match side {
        DockSide::Left => -size * (1.0 - PEEK_SHOWING),
        DockSide::Right => screen.x - size * PEEK_SHOWING,
    };
    Pos2::new(x, rest.y)
}

/** While the microphone is open, a mic badge sits on the side facing the
screen, which stays in view even with Dendri tucked into the edge. */
fn mic_badge(ui: &Ui, view: &DockView<'_>, window: Rect) {
    let voice = &view.conversation.voice;
    if !voice.mic_open() {
        return;
    }
    let live = if voice.is_listening() {
        crate::prompt_bar::mic_rings(view.conversation.mic_level)
    } else {
        widgets::WAITING_RIPPLES
    };
    widgets::badge(
        ui,
        view.look,
        "mic",
        badge_rect(view, window, MIC_BADGE_DOWN),
        live,
    );
}

/// A badge's place on the side facing the screen, `down` as a part of the window.
fn badge_rect(view: &DockView<'_>, window: Rect, down: f32) -> Rect {
    let size = window.width() * MIC_BADGE;
    let inset = window.width() * MIC_BADGE_INSET;
    let x = match view.settings.dock_side {
        DockSide::Left => window.right() - inset,
        DockSide::Right => window.left() + inset,
    };
    let center = Pos2::new(x, window.top() + window.height() * down);
    Rect::from_center_size(center, Vec2::splat(size))
}

/** While something Dendri drew is on the screen, an eraser sits on Dendri, so
one click clears it whatever the task or the model is doing. */
fn eraser_badge(ui: &Ui, view: &DockView<'_>, window: Rect, response: &egui::Response) {
    if !view.drawings {
        return;
    }
    let rect = badge_rect(view, window, ERASER_DOWN);
    widgets::badge(ui, view.look, "eraser", rect, 0.0);
    let hovered = response
        .hover_pos()
        .is_some_and(|pointer| rect.contains(pointer));
    if hovered {
        response.clone().on_hover_text(t("Clear the drawings"));
    }
}

/// Dendri's mood follows the conversation.
fn mood_for(view: &DockView<'_>) -> Mood {
    let conversation = view.conversation;
    if conversation.approval.is_some() {
        return Mood::Paused;
    }
    /* Talking to Dendri gets its hearing look; once the user stops, it thinks
    the words over. Listening only for a stop while it works shows the hearing
    look only while the user talks. */
    if conversation.voice.is_listening() && (!conversation.overhearing || conversation.talking) {
        return Mood::Hearing;
    }
    if conversation.voice.is_understanding() {
        return Mood::Thinking;
    }
    if conversation.is_running() {
        return if conversation.acting() {
            Mood::Working
        } else {
            Mood::Thinking
        };
    }
    // A spoken reply gets Dendri's talking face rather than the finished grin.
    if view.speaking {
        return Mood::Idle;
    }
    if let Some((outcome, at)) = conversation.outcome {
        if at.elapsed().as_secs_f32() < OUTCOME_SECONDS {
            return match outcome {
                Outcome::Finished => Mood::Done,
                Outcome::Failed => Mood::Error,
                Outcome::Stopped => Mood::Paused,
            };
        }
    }
    if view.prompt_open {
        return Mood::Listening;
    }
    Mood::Idle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tucked_position_leaves_part_showing() {
        let settings = UiSettings::default();
        let screen = Vec2::new(1920.0, 1080.0);
        let size = settings.dock_window();
        let rest = rest_position(&settings, screen, size);
        let tucked = tucked_position(DockSide::Right, rest, screen, size);
        let showing = screen.x - tucked.x;
        assert!((showing - size * PEEK_SHOWING).abs() < 0.01);
        assert!(rest.x + size <= screen.x);
    }

    #[test]
    fn rest_position_stays_on_screen() {
        let mut settings = UiSettings {
            dock_y: 1.5,
            ..UiSettings::default()
        };
        let screen = Vec2::new(800.0, 600.0);
        let size = settings.dock_window();
        let low = rest_position(&settings, screen, size);
        assert!(low.y + size <= screen.y);
        settings.dock_y = -1.0;
        settings.dock_side = DockSide::Left;
        let high = rest_position(&settings, screen, size);
        assert!(high.y >= 0.0 && high.x >= 0.0);
    }
}
