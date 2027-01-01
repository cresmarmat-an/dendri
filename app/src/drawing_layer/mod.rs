/*!
    Shows what Dendri and the user have drawn, over every other app. Each
    display with something on it gets one clear window that clicks pass through;
    it is painted again only when a drawing changes, so what is kept on the
    screen costs next to nothing. While the user draws, every display has one
    and it catches the pointer instead.

    `reveal` decides how much of each drawing shows, `canvas` paints it, and
    the watch from `dendri_desktop::underlay` takes a drawing down when what
    it was drawn over moves.
*/

pub mod canvas;
mod inside;
#[cfg(all(test, windows))]
mod live_check;
mod reveal;
mod spotlight;
mod zoom;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendri_agent::drawing::{Board, Shown};
use dendri_desktop::underlay::{UnderlayWatch, Watched};
use dendri_desktop::ScreenRect;
use egui::{Color32, ViewportId};

use crate::look::{self, Look};
use crate::overlay;
use crate::prompt_bar;
use crate::sketch::{self, Sketch};
use crate::ui_settings::UiSettings;
use canvas::{Canvas, Defaults, Item, Textures};
use reveal::{Manner, Reveal};

pub use reveal::Pen;

/// Longest a changing display setup goes unnoticed while drawings show.
const DISPLAYS_CHECKED: Duration = Duration::from_secs(5);

/// How long a drawing that catches the eye goes on doing so, and how long each ring takes.
const PULSES_FOR: Duration = Duration::from_secs(6);
const PULSE_EVERY: Duration = Duration::from_millis(1_200);

/// How the title of every display's layer starts; where the display is follows.
pub const TITLE: &str = "Dendri drawing layer";
/// Windows that no drawing covers or darkens, so what clears the drawings stays in plain sight.
const IN_FRONT: [&str; 2] = [crate::WINDOW_TITLE, prompt_bar::TITLE];

/// What one window shows, shared with its paint callback.
struct Sheet {
    area: ScreenRect,
    /// The window's title. Nothing shows it; the app finds the window by it.
    title: String,
    content: Arc<Mutex<Content>>,
}

#[derive(Default)]
struct Content {
    items: Vec<Item>,
    defaults: Option<Defaults>,
    textures: Textures,
    /// The state of the user's drawing last painted; nothing while it is off.
    sketched: Option<u64>,
}

/// What the layer needs from the app each frame.
pub struct DrawingView<'a> {
    pub look: &'a Look,
    pub settings: &'a UiSettings,
    pub board: &'a Board,
    /// The user's own drawing.
    pub sketch: &'a Sketch,
    /// Dendri is still talking, perhaps about what it drew, so drawings stay.
    pub hold: bool,
    /// Whether the small Dendri stands at a spot, ready to draw.
    pub hand_at: &'a dyn Fn([f32; 2]) -> bool,
}

#[derive(Default)]
pub struct DrawingLayer {
    sheets: Vec<Sheet>,
    displays_at: Option<Instant>,
    reveal: Reveal,
    watch: Option<UnderlayWatch>,
    /// Where the hand was last sent, to tell whether it got there.
    sent_to: Option<[f32; 2]>,
    /// The windows catch the pointer, for the user to draw.
    catching: bool,
}

impl DrawingLayer {
    /// Whether anything is on the screen.
    pub fn is_open(&self) -> bool {
        !self.sheets.is_empty()
    }

    /** Shows what is on the board and answers where the small Dendri's hand
    belongs while something is being drawn. */
    pub fn show(&mut self, ctx: &egui::Context, view: &DrawingView<'_>) -> Option<Pen> {
        let now = Instant::now();
        let look = view.look;
        let fade = Duration::from_secs_f32(if look.reduce_motion {
            0.0
        } else {
            look.theme.motion.slow
        });
        let usual = Duration::from_secs_f32(view.settings.highlight_secs.max(1.0));
        let mut shown = view.board.on_screen(now, usual, fade, view.hold);
        if !view.settings.show_pointer {
            shown.retain(|shown| !shown.drawing.hint);
        }
        let sketching = view.sketch.is_on();
        if self.catching && !sketching {
            // At once: the apps underneath get the pointer back before anything is painted.
            self.sheets
                .iter()
                .for_each(|sheet| overlay::release(&sheet.title));
        }
        self.catching = sketching;
        if shown.is_empty() && !sketching {
            self.close();
            return None;
        }
        let manner = Manner {
            instant: look.reduce_motion,
            hand: view.settings.show_pointer,
            hand_arrived: self.sent_to.is_some_and(|spot| (view.hand_at)(spot)),
        };
        let (progress, pen) = self.reveal.step(&shown, manner, now);
        self.sent_to = pen.map(Pen::at);
        self.watch_under(ctx, &shown, view.board);
        self.keep_displays_known(now);
        let items: Vec<Item> = shown
            .iter()
            .zip(&progress)
            .map(|(shown, progress)| Item {
                drawing: Arc::clone(&shown.drawing),
                progress: *progress,
                opacity: shown
                    .leaving
                    .map_or(1.0, |at| 1.0 - share_of(now, at, fade)),
                pulse: pulse_of(shown, now).filter(|_| !look.reduce_motion),
            })
            .collect();
        let moving = pen.is_some()
            || shown.iter().any(|shown| shown.leaving.is_some())
            || items.iter().any(|item| item.pulse.is_some());
        self.paint(ctx, &items, view);
        if moving {
            ctx.request_repaint();
        } else if let Some(wait) = next_to_leave(&shown, usual, now) {
            ctx.request_repaint_after(wait);
        }
        pen
    }

    fn close(&mut self) {
        self.sheets.clear();
        self.displays_at = None;
        self.reveal = Reveal::default();
        self.watch = None;
        self.sent_to = None;
        self.catching = false;
    }

    /// Watches what is under every drawing that is not kept.
    fn watch_under(&mut self, ctx: &egui::Context, shown: &[Shown], board: &Board) {
        let list: Vec<Watched> = shown
            .iter()
            .filter(|shown| !shown.drawing.keep && shown.leaving.is_none())
            .map(|shown| Watched {
                id: shown.drawing.id,
                area: rect_of(shown.drawing.footprint()),
            })
            .collect();
        if list.is_empty() {
            self.watch = None;
            return;
        }
        self.watch
            .get_or_insert_with(|| {
                let board = board.clone();
                let ctx = ctx.clone();
                UnderlayWatch::start(Box::new(move |id| {
                    board.let_go(id, Instant::now());
                    ctx.request_repaint_of(ViewportId::ROOT);
                }))
            })
            .set(list);
    }

    fn keep_displays_known(&mut self, now: Instant) {
        let known = self
            .displays_at
            .is_some_and(|at| now.saturating_duration_since(at) < DISPLAYS_CHECKED);
        if known {
            return;
        }
        self.displays_at = Some(now);
        let areas: Vec<ScreenRect> = match dendri_desktop::displays() {
            Ok(displays) => displays.iter().map(ScreenRect::from).collect(),
            Err(error) => {
                tracing::debug!(%error, "no displays for the drawings");
                return;
            }
        };
        self.sheets.retain(|sheet| areas.contains(&sheet.area));
        for area in areas {
            if self.sheets.iter().all(|sheet| sheet.area != area) {
                self.sheets.push(Sheet {
                    area,
                    title: format!("{TITLE} {} {}", area.x, area.y),
                    content: Arc::default(),
                });
            }
        }
    }

    /// Hands each display its drawings, and has its window painted again when they changed.
    fn paint(&self, ctx: &egui::Context, items: &[Item], view: &DrawingView<'_>) {
        let defaults = defaults(view.look, view.settings);
        let guide = view.look.accent();
        let sketched = view.sketch.is_on().then(|| view.sketch.version());
        for sheet in &self.sheets {
            let here: Vec<Item> = items
                .iter()
                .filter(|item| touches(rect_of(item.drawing.footprint()), sheet.area))
                .cloned()
                .collect();
            if here.is_empty() && sketched.is_none() {
                continue;
            }
            let id = ViewportId::from_hash_of(&sheet.title);
            {
                let mut content = lock(&sheet.content);
                if content.items != here
                    || content.defaults.as_ref() != Some(&defaults)
                    || content.sketched != sketched
                {
                    content.items = here;
                    content.defaults = Some(defaults.clone());
                    content.sketched = sketched;
                    ctx.request_repaint_of(id);
                }
            }
            let title = sheet.title.clone();
            let builder = overlay::window(&title);
            let content = Arc::clone(&sheet.content);
            let area = sheet.area;
            let sketch = view.sketch.clone();
            let board = view.board.clone();
            ctx.show_viewport_deferred(id, builder, move |ui, _class| {
                let ctx = ui.ctx().clone();
                let sketching = sketch.is_on();
                if !overlay::covers(&ctx, &title, area, &IN_FRONT, sketching) {
                    // Not over its display yet; the next frame finds it there.
                    ctx.request_repaint();
                    return;
                }
                let content = &mut *lock(&content);
                let Some(defaults) = &content.defaults else {
                    return;
                };
                let painter = ctx.layer_painter(egui::LayerId::background());
                let canvas = Canvas {
                    painter: &painter,
                    defaults,
                    area,
                    pixels_per_point: ctx.pixels_per_point(),
                };
                if sketching {
                    let place = |at| canvas.pixels(at);
                    if sketch::take_pointer(&ctx, &sketch, &board, place) {
                        ctx.request_repaint_of(ViewportId::ROOT);
                    }
                }
                canvas.draw(&content.items, &mut content.textures);
                if sketching {
                    sketch::guides(&ctx, &canvas, &sketch, &board, &content.items, guide);
                }
            });
        }
    }
}

fn lock(content: &Mutex<Content>) -> std::sync::MutexGuard<'_, Content> {
    // A panic while painting leaves plain data behind, still safe to use.
    content
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The colors and sizes a drawing takes when it names none: the user's, or the theme's.
fn defaults(look: &Look, settings: &UiSettings) -> Defaults {
    let theme = &look.theme;
    let own = |chosen: Option<[u8; 3]>, theme: Color32| {
        chosen.map_or(theme, |[red, green, blue]| {
            Color32::from_rgb(red, green, blue)
        })
    };
    Defaults {
        line: own(settings.ink.line, look.accent()),
        note_ink: own(settings.ink.text, look::color(theme.palette.accent_ink)),
        note_fill: own(settings.ink.background, look.accent()),
        thickness: theme.pointer.line_width,
        label_size: theme.type_scale.body,
        label_gap: theme.pointer.label_gap,
        corner: theme.radius.control,
        hint_fill: theme.pointer.hint_fill,
    }
}

fn share_of(now: Instant, since: Instant, whole: Duration) -> f32 {
    if whole.is_zero() {
        return 1.0;
    }
    (now.saturating_duration_since(since).as_secs_f32() / whole.as_secs_f32()).min(1.0)
}

/// How far the ring of a drawing's pulse has traveled, 0 to 1, while it pulses.
fn pulse_of(shown: &Shown, now: Instant) -> Option<f32> {
    let age = now.saturating_duration_since(shown.since);
    (shown.drawing.style.pulse && age < PULSES_FOR)
        .then(|| (age.as_secs_f32() / PULSE_EVERY.as_secs_f32()).fract())
}

/// Time until the first drawing leaves by itself; nothing when all are kept.
fn next_to_leave(shown: &[Shown], usual: Duration, now: Instant) -> Option<Duration> {
    shown
        .iter()
        .filter(|shown| !shown.drawing.keep)
        .map(|shown| {
            let stays = shown.drawing.seconds.map_or(usual, Duration::from_secs_f32);
            (shown.since + stays).saturating_duration_since(now)
        })
        .min()
        // Held past its time while Dendri talks, so look again in a moment.
        .map(|wait| wait.max(Duration::from_millis(100)))
}

fn rect_of([left, top, right, bottom]: [f32; 4]) -> ScreenRect {
    ScreenRect {
        x: left.floor() as i32,
        y: top.floor() as i32,
        width: (right - left).ceil() as i32,
        height: (bottom - top).ceil() as i32,
    }
}

/// Whether any of `rect` is on a display; a straight line has no width and still counts.
fn touches(rect: ScreenRect, display: ScreenRect) -> bool {
    rect.x <= display.x + display.width
        && rect.x + rect.width >= display.x
        && rect.y <= display.y + display.height
        && rect.y + rect.height >= display.y
}
