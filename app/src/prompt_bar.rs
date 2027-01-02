/*!
    The prompt bar, beside Dendri with nothing behind it: one row with the text
    field, send, drawing, the voice toggle and settings, which grows as a long
    request wraps, the drawing tools while the user draws, and the activity feed as separate bubbles under the row, or above it
    when Dendri sits low on the screen. The field has no length limit of its
    own; Enter sends and Shift+Enter starts a new line.

    The window keeps one size and place while Dendri stays put, because resizing
    a transparent window shows a blank frame. It also covers Dendri, so the
    buttons can come out of it, see `emerge`. Clicks on its empty parts fall
    through to whatever is underneath.
*/

use std::path::PathBuf;
use std::time::Instant;

use dendri_agent::drawing::Board;
use dendri_agent::plans::Reminder;
use dendri_agent::{AgentSettings, ControlMode};
use dendri_core::i18n::t;
use dendri_core::tr;
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align, Key, KeyboardShortcut, Layout, Modifiers, Pos2, Rect, ScrollArea, TextEdit, Ui,
    UiBuilder, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};

use crate::agenda::Due;
use crate::alerts::AlertAnswer;
use crate::attachments::{self, Suggestion};
use crate::click_through::{self, ClickThrough};
use crate::emerge::{self, Emergence, Parts};
use crate::feed::{FeedMemory, FeedView};
use crate::goo::Skin;
use crate::look::Look;
use crate::narrator::SpeechSettings;
use crate::pace;
use crate::paint;
use crate::panel;
use crate::sketch::{self, Sketch, StripView};
use crate::state::{Conversation, VoiceState};
use crate::ui_settings::DockSide;
use crate::widgets::{self, Tone};

/// The window's title. Nothing shows it; the app finds the window by it.
pub const TITLE: &str = "Dendri prompt bar";
/// Space between Dendri and the bar.
const GAP: f32 = 2.0;
/// Height of the row with one line of text; every button in it is this tall.
pub(crate) const ROW_HEIGHT: f32 = 36.0;
/** Most of the window the row may take as a long request grows it, so the
feed keeps room; past this the text scrolls inside the field. */
const ROW_SHARE: f32 = 0.6;
/// The most height the feed may take; longer feeds scroll.
const FEED_ROOM: f32 = 520.0;

/// What the user did in the bar.
pub enum PromptAction {
    Send,
    Stop,
    OpenSettings,
    /// Opens Settings on the Models page.
    OpenModels,
    Close,
    Answer(bool),
    ToggleVoice,
    /// Opens a Windows settings page that fixes voice.
    FixVoice(&'static str),
    DismissVoice,
    /// Saves the offered workflow, or declines it for good.
    KeepWorkflow(bool),
    /// Files were dropped on the bar.
    Attach(Vec<PathBuf>),
    /// Takes back what was attached.
    Detach,
    /// Sends this request with what is attached.
    Suggested(&'static Suggestion),
    /// Answers a reminder or a scheduled task.
    Answered(AlertAnswer),
    /// Takes everything drawn off the screen.
    ClearDrawings,
    /// Starts or ends drawing on the screen.
    ToggleSketch,
}

/// What the bar shows this frame.
pub struct PromptView<'a> {
    pub look: &'a Look,
    pub conversation: &'a mut Conversation,
    pub agent: &'a AgentSettings,
    pub mode: ControlMode,
    /// How to stop Dendri, as the user would press it.
    pub stop_keys: &'a str,
    pub voice_hotkey: &'a str,
    /// Shows what Dendri sees while it works.
    pub show_glimpse: bool,
    /// A setup problem that stops runs from working, shown until it is fixed.
    pub setup_problem: Option<&'a str>,
    /// How answers are given, so spoken-only ones stay out of the feed.
    pub speech: &'a SpeechSettings,
    /// Dendri's window and side, to sit beside it.
    pub anchor: Rect,
    /// The middle of Dendri's body on the screen this moment and half its width, which the buttons come out of.
    pub body: (Pos2, f32),
    pub side: DockSide,
    pub screen: Vec2,
    pub width: f32,
    /// Reminders ringing and scheduled tasks waiting for a yes.
    pub reminders: &'a [Reminder],
    pub tasks: &'a [Due],
    /// Something is drawn on the screen.
    pub drawings: bool,
    /// The user's own drawing, and what is drawn.
    pub sketch: &'a Sketch,
    pub board: &'a Board,
}

#[derive(Default)]
pub struct PromptBar {
    pub open: bool,
    /// The feed's measured height, to stack it upward from the row.
    feed_height: f32,
    /// The height the text field wanted last frame, which sets the row's height.
    field_height: f32,
    focus_pending: bool,
    /** Whether the window took the keyboard as it opened. Kept while it is
    open, because the windowing library remakes a window when this changes. */
    opened_active: bool,
    clicks: ClickThrough,
    feed: FeedMemory,
    /// Where the Settings button rests on the screen.
    settings_button: Option<Rect>,
    /// How far the row has come out of Dendri. It is still going back in for a moment after closing.
    emergence: Emergence,
    /// Whether the window reaches over Dendri, for the buttons to come out of it.
    reaches: bool,
}

/// Where the window goes and which way the feed grows from the row.
pub(crate) struct Placement {
    pub position: Pos2,
    pub size: Vec2,
    /// The row and the feed, inside the window.
    pub content: Rect,
    pub feed_above: bool,
}

/// Transparent room around everything so shadows fade out before the window edge.
pub(crate) fn shadow_room(look: &Look) -> f32 {
    paint::shadow_room(&paint::card_shadow(look))
}

impl PromptBar {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("dendri-prompt-bar")
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.show_bar();
        }
    }

    /// Opens the bar and puts the cursor in the text field.
    pub fn show_bar(&mut self) {
        self.open_window(true);
        self.focus_pending = true;
    }

    /// Opens the bar for news, without taking the keyboard from what the user is typing in.
    pub fn show_quietly(&mut self) {
        self.open_window(false);
    }

    fn open_window(&mut self, active: bool) {
        if !self.open && self.emergence.is_inside() {
            self.opened_active = active;
            // A new window starts out catching clicks.
            self.clicks = ClickThrough::default();
            /* Where the system does not say where the cursor is, the window catches
            every click over all of it, so it must not lie over Dendri. */
            self.reaches = click_through::works();
        }
        self.open = true;
    }

    /// Where the Settings button is on the screen, while the bar is open.
    pub fn settings_button(&self) -> Option<Rect> {
        self.settings_button.filter(|_| self.open)
    }

    /// What the bar is doing, for the log, while it moves.
    pub fn motion(&self) -> Option<&'static str> {
        self.emergence.is_moving().then_some(if self.open {
            "prompt bar opening"
        } else {
            "prompt bar closing"
        })
    }

    /// Closes the bar at once. Its buttons go back into Dendri on their own time and take no clicks.
    pub fn close(&mut self) {
        self.open = false;
        self.focus_pending = false;
    }

    /// Shows the bar's window when open and returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, mut view: PromptView<'_>) -> Vec<PromptAction> {
        let mut actions = Vec::new();
        let at = if self.reaches {
            self.emergence.step(ctx, view.look, self.open)
        } else {
            self.emergence.jump(self.open)
        };
        if !self.open && self.emergence.is_inside() {
            return actions;
        }
        let room = shadow_room(view.look);
        let place = Place {
            anchor: view.anchor,
            side: view.side,
            screen: view.screen,
            width: view.width,
            room,
            reaches: self.reaches,
        };
        let placement = place.window();
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_taskbar(false)
            .with_active(self.opened_active)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(placement.size)
            .with_position(placement.position);
        let focus = std::mem::take(&mut self.focus_pending);
        pace::show_window(ctx, Self::id(), "bar", builder, |ui| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                actions.push(PromptAction::Close);
            }
            let dropped = attachments::dropped(ui.ctx());
            if !dropped.is_empty() {
                actions.push(PromptAction::Attach(dropped));
            }
            let mut hits = Vec::new();
            self.contents(
                ui,
                &mut view,
                &placement,
                at,
                focus,
                &mut hits,
                &mut actions,
            );
            if !self.open {
                // Only the picture of the bar is left.
                hits.clear();
            }
            self.clicks.update(ui.ctx(), TITLE, &hits);
        });
        if !self.open {
            actions.clear();
        }
        actions
    }

    #[allow(clippy::too_many_arguments)]
    fn contents(
        &mut self,
        ui: &mut Ui,
        view: &mut PromptView<'_>,
        placement: &Placement,
        at: f32,
        focus: bool,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        let (content, feed_above) = (placement.content, placement.feed_above);
        let gap = look.theme.spacing.normal;
        let sketching = view.sketch.is_on();
        if sketching {
            self.sketch_keys(ui, view, actions);
        }
        // A long request grows the row away from Dendri, so the buttons stay put.
        let row_height = row_height(self.field_height, content.height());
        let row_top = if feed_above {
            content.bottom() - row_height
        } else {
            content.top()
        };
        let row_rect = Rect::from_min_size(
            Pos2::new(content.left(), row_top),
            Vec2::new(content.width(), row_height),
        );
        let row = ui
            .scope_builder(UiBuilder::new().max_rect(row_rect), |ui| {
                let mut parts = Parts::new(ui, ROW_HEIGHT);
                let done = row(
                    ui, view, row_height, feed_above, focus, &mut parts, hits, actions,
                );
                let (body, girth) = view.body;
                let dendri = (body - placement.position.to_vec2(), girth);
                parts.emerge(ui, look, at, dendri);
                done
            })
            .inner;
        self.settings_button = Some(row.settings.translate(placement.position.to_vec2()));
        if (row.field_height - self.field_height).abs() > 0.5 {
            self.field_height = row.field_height;
            ui.ctx().request_repaint();
        }
        let mut feed_area = if feed_above {
            Rect::from_min_max(content.min, Pos2::new(content.right(), row_top - gap))
        } else {
            Rect::from_min_max(Pos2::new(content.left(), row_rect.bottom()), content.max)
        };
        if sketching {
            let height = sketch::strip_height(ROW_HEIGHT, gap);
            let mut area = feed_area;
            if feed_above {
                area.min.y = area.bottom() - height;
                feed_area.max.y = area.top() - gap;
            } else {
                area.min.y += gap;
                area.max.y = area.top() + height;
                feed_area.min.y = area.bottom();
            }
            let strip = StripView {
                look,
                sketch: view.sketch,
                board: view.board,
                area,
                button: ROW_HEIGHT,
                from: row.pencil,
            };
            if sketch::show_strip(ui, &strip, hits) {
                // The keyboard goes back to the text field, for the question about the drawing.
                self.focus_pending = true;
            }
        }
        ui.scope(|ui| {
            ui.multiply_opacity(emerge::feed_opacity(at));
            self.feed_area(ui, view, feed_area, feed_above, hits, actions);
        });
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            actions.push(PromptAction::Close);
        }
    }

    /** Keys that work while the user draws: Delete takes what the eraser picked,
    Ctrl+Z undoes a drawing while there are no words to undo, and Esc ends
    drawing and leaves the bar open. */
    fn sketch_keys(&mut self, ui: &Ui, view: &PromptView<'_>, actions: &mut Vec<PromptAction>) {
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if !view.sketch.picked().is_empty() && pressed(Modifiers::NONE, Key::Delete) {
            view.sketch.delete(view.board, Instant::now());
        }
        if view.conversation.draft.is_empty() && pressed(Modifiers::COMMAND, Key::Z) {
            view.sketch.undo(view.board, Instant::now());
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            actions.push(PromptAction::ToggleSketch);
        }
    }

    /** The feed in its own scrolling area. Stacked above the row, it sits on the
    row using last frame's height, which only moves the bubbles, not the window. */
    fn feed_area(
        &mut self,
        ui: &mut Ui,
        view: &PromptView<'_>,
        area: Rect,
        above: bool,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        if area.height() <= 0.0 {
            return;
        }
        let height = if above {
            self.feed_height.min(area.height())
        } else {
            area.height()
        };
        let top = if above {
            area.bottom() - height
        } else {
            area.top()
        };
        let rect =
            Rect::from_min_size(Pos2::new(area.left(), top), Vec2::new(area.width(), height));
        let feed_view = FeedView {
            look: view.look,
            conversation: &*view.conversation,
            mode: view.mode,
            stop_keys: view.stop_keys,
            voice_hotkey: view.voice_hotkey,
            show_glimpse: view.show_glimpse,
            needs_model: view.agent.provider.is_empty() || view.agent.model.is_empty(),
            setup_problem: view.setup_problem,
            speech: view.speech,
            reminders: view.reminders,
            tasks: view.tasks,
            // The drawing tools have a button for it already.
            drawings: view.drawings && !view.sketch.is_on(),
            above,
        };
        let feed = &mut self.feed;
        let output = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(side_align(view.side))),
                |ui| {
                    widgets::keep_scroll_bars(ui);
                    ScrollArea::vertical()
                        .id_salt("dendri-feed")
                        .max_height(rect.height())
                        .auto_shrink([false, true])
                        .stick_to_bottom(true)
                        .show(ui, |ui| feed.show(ui, &feed_view, hits, actions))
                },
            )
            .inner;
        let measured = output.content_size.y;
        if (measured - self.feed_height).abs() > 0.5 {
            self.feed_height = measured;
            ui.ctx().request_repaint();
        }
    }
}

/// What decides where the bar's window goes.
pub(crate) struct Place {
    /// Dendri's window.
    pub anchor: Rect,
    pub side: DockSide,
    pub screen: Vec2,
    pub width: f32,
    /// Clear room for shadows on every side.
    pub room: f32,
    /// Whether the window also covers Dendri, so what comes out of it crosses no window edge.
    pub reaches: bool,
}

impl Place {
    /** The bar's window: as wide as the setting, tall enough for the row and a full
    feed, beside Dendri with the row level with the middle of its body, growing
    down from the row or up from it, whichever side of the screen has more room.
    It only moves when Dendri does. */
    pub fn window(&self) -> Placement {
        let Self {
            anchor,
            screen,
            room,
            ..
        } = *self;
        let width = self.width + room * 2.0;
        let x = match self.side {
            DockSide::Right => anchor.left() - width - GAP + room,
            DockSide::Left => anchor.right() + GAP - room,
        };
        let x = x.clamp(-room, (screen.x - width + room).max(-room));
        let body = paint::mascot_point(anchor, dendri_mascot::BODY_CENTER);
        let row_top = (body.y - ROW_HEIGHT / 2.0).clamp(0.0, (screen.y - ROW_HEIGHT).max(0.0));
        let wanted = ROW_HEIGHT + FEED_ROOM;
        // The feed ends above the taskbar, which would cover its last lines.
        let below = (screen.y - panel::SCREEN_MARGIN - row_top).max(ROW_HEIGHT);
        let above = row_top + ROW_HEIGHT;
        let feed_above = below < wanted && above > below;
        let (top, height) = if feed_above {
            let height = wanted.min(above);
            (row_top + ROW_HEIGHT - height, height)
        } else {
            (row_top, wanted.min(below))
        };
        let bar = Rect::from_min_size(
            Pos2::new(x, top - room).round(),
            Vec2::new(width, height + room * 2.0).round(),
        );
        let mut window = bar;
        if self.reaches {
            window.min.x = window.min.x.min(anchor.left().round());
            window.max.x = window.max.x.max(anchor.right().round());
        }
        Placement {
            position: window.min,
            size: window.size(),
            content: bar.shrink(room).translate(-window.min.to_vec2()),
            feed_above,
        }
    }
}

/// The row's height: one line, or as tall as the text wants up to its share of `room`.
fn row_height(wanted: f32, room: f32) -> f32 {
    wanted.min(room * ROW_SHARE).max(ROW_HEIGHT)
}

/// What the bar needs to know of its row once it is laid out.
struct Row {
    /// The height the field's text wants.
    field_height: f32,
    /// The middle of the drawing button, where the drawing tools come from.
    pencil: Pos2,
    settings: Rect,
}

/** Text field, send, drawing, voice and settings, left to right. The row fills from the
right so the buttons keep their size and the field takes what is left. The
buttons sit on the row's edge nearest Dendri: the top, or the bottom when the
feed is above. */
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    view: &mut PromptView<'_>,
    height: f32,
    feed_above: bool,
    focus: bool,
    parts: &mut Parts,
    hits: &mut Vec<Rect>,
    actions: &mut Vec<PromptAction>,
) -> Row {
    let look = view.look;
    let running = view.conversation.is_running();
    let listening = view.conversation.voice.is_listening();
    let waiting = view.conversation.voice == VoiceState::Waiting;
    let size = Vec2::new(ui.available_width(), height);
    let align = if feed_above { Align::Max } else { Align::Min };
    let mut wanted = ROW_HEIGHT;
    let mut pencil = Pos2::ZERO;
    let mut settings_button = Rect::NOTHING;
    let row = ui.allocate_ui_with_layout(size, Layout::right_to_left(align), |ui| {
        let settings = widgets::icon_button(ui, look, "sliders", ROW_HEIGHT, Tone::Raised, false);
        settings_button = settings.rect;
        parts.add(ui, settings.rect, widgets::skin(look, Tone::Raised));
        if settings.on_hover_text(t("Settings")).clicked() {
            actions.push(PromptAction::OpenSettings);
        }
        let voice = widgets::icon_button(
            ui,
            look,
            "mic",
            ROW_HEIGHT,
            voice_tone(listening),
            listening,
        );
        // The rings swell with the microphone's level, so the user sees Dendri hears them.
        let live = if listening {
            mic_rings(view.conversation.mic_level)
        } else if waiting {
            widgets::WAITING_RIPPLES
        } else {
            0.0
        };
        widgets::ripples(ui, look, voice.rect.center(), ROW_HEIGHT / 2.0, live);
        parts.add(ui, voice.rect, widgets::skin(look, voice_tone(listening)));
        let voice_hint = tr!("Talk to Dendri. Click, or hold {}", view.voice_hotkey);
        if voice.on_hover_text(voice_hint).clicked() {
            actions.push(PromptAction::ToggleVoice);
        }
        if view.board.can_show() {
            let sketching = view.sketch.is_on();
            let tone = if sketching {
                Tone::Accent
            } else {
                Tone::Raised
            };
            // Dendri needs the screen while it works, and moving the mouse stops it.
            let button = ui.add_enabled_ui(!running, |ui| {
                widgets::icon_button(ui, look, "pen", ROW_HEIGHT, tone, sketching)
            });
            let button = button.inner;
            pencil = button.rect.center();
            parts.add(ui, button.rect, widgets::skin(look, tone));
            let hint = if sketching {
                t("Done drawing")
            } else {
                t("Draw on the screen to show Dendri something")
            };
            if button.on_hover_text(hint).clicked() {
                actions.push(PromptAction::ToggleSketch);
            }
        }
        // While Dendri works, typed words turn Stop into Send, which hands them to the run.
        let stops = running && view.conversation.draft.trim().is_empty();
        let (send_icon, send_tone, hint) = if stops {
            ("stop", Tone::Dark, t("Stop"))
        } else if running {
            ("send", Tone::Accent, t("Add to what Dendri is doing"))
        } else {
            ("send", Tone::Accent, t("Send"))
        };
        let send = widgets::icon_button(ui, look, send_icon, ROW_HEIGHT, send_tone, stops);
        parts.add(ui, send.rect, widgets::skin(look, send_tone));
        if send.on_hover_text(hint).clicked() {
            actions.push(if stops {
                PromptAction::Stop
            } else {
                PromptAction::Send
            });
        }
        let hint_text = if listening {
            t("Listening")
        } else if !view.conversation.attachments.is_empty() {
            t("What should Dendri do with it?")
        } else if !running && view.board.unseen_mark().is_some() {
            t("Ask about what you drew")
        } else {
            t("Ask Dendri to do something")
        };
        // Enter sends; Shift+Enter starts a new line, and pasted lines stay as they are.
        let edit = TextEdit::multiline(&mut view.conversation.draft)
            .id_salt("dendri-prompt")
            .hint_text(hint_text)
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
        let pill = Rect::from_min_size(
            ui.available_rect_before_wrap().min,
            Vec2::new(ui.available_width(), height),
        );
        let (field, field_wants) = widgets::field_pill(ui, look, ROW_HEIGHT, height, edit);
        let (top, bottom) = paint::card_colors(look);
        parts.add(ui, pill, Skin { top, bottom });
        wanted = field_wants;
        if focus {
            field.request_focus();
            // Words put in the field for the user are there to be added to.
            let end = CCursor::new(view.conversation.draft.chars().count());
            let mut state = TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(end)));
            state.store(ui.ctx(), field.id);
        }
        let submitted = field.has_focus()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        if submitted {
            actions.push(PromptAction::Send);
        }
    });
    hits.push(row.response.rect);
    Row {
        field_height: wanted,
        pencil,
        settings: settings_button,
    }
}

/// Bubbles and controls hug the side Dendri is on.
fn side_align(side: DockSide) -> Align {
    match side {
        DockSide::Right => Align::Max,
        DockSide::Left => Align::Min,
    }
}

/** Ring strength for a microphone level: a steady glow that rises with the
voice. Speech peaks sit low on the meter, so the level is lifted before use. */
pub fn mic_rings(level: f32) -> f32 {
    0.45 + 0.55 * level.clamp(0.0, 1.0).sqrt()
}

fn voice_tone(listening: bool) -> Tone {
    if listening {
        Tone::Accent
    } else {
        Tone::Raised
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Dock;
    use crate::feed::WORDS_HEIGHT;
    use crate::page_stage::{self, Stage};
    use crate::software_render::SoftwareRenderer;
    use crate::ui_settings::UiSettings;
    use dendri_core::Shade;

    const SCREEN: Vec2 = Vec2::new(1920.0, 1080.0);
    const ROOM: f32 = 20.0;

    fn place(anchor: Rect, side: DockSide, reaches: bool) -> Place {
        Place {
            anchor,
            side,
            screen: SCREEN,
            width: 560.0,
            room: ROOM,
            reaches,
        }
    }

    fn at(y: f32) -> Placement {
        let anchor = Rect::from_center_size(Pos2::new(1800.0, y), Vec2::splat(120.0));
        place(anchor, DockSide::Right, false).window()
    }

    #[test]
    fn the_feed_grows_toward_the_roomier_side_and_the_window_stays_on_screen() {
        let high = at(200.0);
        assert!(!high.feed_above);
        let low = at(1000.0);
        assert!(low.feed_above);
        for placed in [high, low] {
            assert!(placed.position.y + ROOM >= -0.5);
            assert!(placed.position.y + placed.size.y - ROOM <= SCREEN.y + 0.5);
            assert!(placed.position.x + placed.size.x - ROOM <= SCREEN.x + 0.5);
        }
    }

    #[test]
    fn the_row_is_level_with_dendris_body_at_every_size_and_place() {
        let mut stacked = [false; 2];
        for dock_side in [DockSide::Left, DockSide::Right] {
            for mascot_size in [48.0, 84.0, 113.0, 160.0] {
                for dock_y in [0.0, 0.3, 0.62, 0.95, 1.0] {
                    let settings = UiSettings {
                        dock_side,
                        mascot_size,
                        dock_y,
                        ..UiSettings::default()
                    };
                    let anchor = Dock::new(&settings).window_rect(&settings);
                    let placed = place(anchor, dock_side, true).window();
                    let row_top = if placed.feed_above {
                        placed.content.bottom() - ROW_HEIGHT
                    } else {
                        placed.content.top()
                    } + placed.position.y;
                    let body = anchor.top()
                        + anchor.height() * dendri_mascot::BODY_CENTER.y
                            / dendri_mascot::DESIGN_SIZE;
                    let off = row_top + ROW_HEIGHT / 2.0 - body;
                    assert!(
                        off.abs() <= 1.0,
                        "{dock_side:?}, size {mascot_size}, at {dock_y}: the row is off by {off}"
                    );
                    stacked[usize::from(placed.feed_above)] = true;
                }
            }
        }
        assert_eq!(stacked, [true, true], "both ways of stacking were tried");
    }

    #[test]
    fn a_window_that_reaches_dendri_covers_it_and_moves_nothing_in_the_bar() {
        for side in [DockSide::Left, DockSide::Right] {
            let settings = UiSettings {
                dock_side: side,
                ..UiSettings::default()
            };
            let anchor = Dock::new(&settings).window_rect(&settings);
            let [short, long] = [false, true].map(|reaches| place(anchor, side, reaches).window());
            let on_screen =
                |placed: &Placement| placed.content.translate(placed.position.to_vec2());
            assert_eq!(on_screen(&short), on_screen(&long));
            let window = Rect::from_min_size(long.position, long.size);
            assert!(window
                .expand(0.5)
                .contains_rect(anchor.with_max_y(anchor.top())));
            assert!(long.size.x > short.size.x);
        }
    }

    #[test]
    fn a_long_request_grows_the_row_up_to_its_share_and_no_further() {
        assert_eq!(row_height(10.0, 500.0), ROW_HEIGHT);
        assert_eq!(row_height(120.0, 500.0), 120.0);
        assert_eq!(row_height(10_000.0, 500.0), 500.0 * ROW_SHARE);
        assert_eq!(row_height(10_000.0, 20.0), ROW_HEIGHT);
    }

    /// The reply of a real service to a request its credits do not cover, as long as they come.
    const LONG_PROBLEM: &str = "OpenAI-compatible API answered 402: {\"error\":{\"message\":\"This request requires more credits, or fewer max_tokens. You requested up to 65536 tokens, but can only afford 9411. To increase, visit https://openrouter.ai/settings/credits and add more credits\",\"code\":402,\"metadata\":{\"provider_name\":null,\"previous_errors\":[{\"code\":402,\"message\":\"This request requires more credits, or fewer max_tokens. You requested up to 65536 tokens, but can only afford 9411.\"}]}},\"user_id\":\"user_2abcdefghijklmnopqrstuvwxyz\"}";

    /// Where a bar is tried: the screen's height in points, Dendri's place down it, side and scale.
    type Spot = (f32, f32, DockSide, f32);

    /// A small and a large screen at 100% to 150%, with Dendri at the top, middle and bottom.
    const SPOTS: [Spot; 6] = [
        (1080.0, 0.1, DockSide::Right, 1.0),
        (1080.0, 0.5, DockSide::Left, 1.0),
        (768.0, 0.45, DockSide::Right, 1.0),
        (614.0, 0.4, DockSide::Left, 1.25),
        (512.0, 0.62, DockSide::Right, 1.5),
        (720.0, 0.95, DockSide::Left, 1.5),
    ];

    fn failed(problem: &str) -> Conversation {
        Conversation {
            error: Some(problem.into()),
            ..Conversation::default()
        }
    }

    /** Draws the whole bar and returns its picture, whether the feed is above
    the row, and where the row and then each bubble went. */
    fn drawn(
        stage: &mut Stage,
        (height, place, side, scale): Spot,
        conversation: &mut Conversation,
    ) -> (image::RgbaImage, bool, Vec<Rect>) {
        let screen = Vec2::new(height * 16.0 / 9.0, height);
        let y = height * place;
        let mut hits = Vec::new();
        let x = match side {
            DockSide::Right => screen.x - 60.0,
            DockSide::Left => 60.0,
        };
        let anchor = Rect::from_center_size(Pos2::new(x, y), Vec2::splat(109.0));
        let placed = Place {
            anchor,
            side,
            screen,
            width: 560.0,
            room: shadow_room(&stage.look),
            reaches: false,
        }
        .window();
        let mut bar = PromptBar::default();
        let agent = AgentSettings {
            provider: "byok:x".into(),
            model: "some-model".into(),
            ..AgentSettings::default()
        };
        let picture = stage.picture(placed.size, scale, |ui, page| {
            hits.clear();
            let mut view = PromptView {
                look: page.look,
                conversation: &mut *conversation,
                agent: &agent,
                mode: ControlMode::Ask,
                stop_keys: "Esc twice",
                voice_hotkey: "Ctrl+Alt+V",
                show_glimpse: false,
                setup_problem: None,
                speech: &SpeechSettings::default(),
                anchor,
                body: (anchor.center(), 0.0),
                side,
                screen,
                width: 560.0,
                reminders: &[],
                tasks: &[],
                drawings: false,
                sketch: &Sketch::default(),
                board: &Board::new(true),
            };
            bar.contents(
                ui,
                &mut view,
                &placed,
                1.0,
                false,
                &mut hits,
                &mut Vec::new(),
            );
        });
        (picture, placed.feed_above, hits)
    }

    #[test]
    fn a_problem_never_touches_the_row_and_stays_inside_the_window() {
        let endless = LONG_PROBLEM.repeat(12);
        for spot in SPOTS {
            for problem in ["No.", LONG_PROBLEM, &endless] {
                let mut stage = Stage::new("bar-gap", Shade::Dark);
                let gap = stage.look.theme.spacing.normal;
                let (picture, above, hits) = drawn(&mut stage, spot, &mut failed(problem));
                let (row, bubble) = (hits[0], hits[1]);
                let apart = if above {
                    row.top() - bubble.bottom()
                } else {
                    bubble.top() - row.bottom()
                };
                assert!(apart >= gap - 0.5, "{apart} apart at {spot:?}");
                let window = Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(picture.width() as f32, picture.height() as f32) / spot.3,
                );
                assert!(window.contains_rect(bubble), "{bubble:?} at {spot:?}");
                if problem == endless {
                    assert!(bubble.height() >= WORDS_HEIGHT, "{bubble:?} at {spot:?}");
                }
            }
        }
    }

    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_a_long_problem_for_a_look() {
        let Some(out) = page_stage::picture_folder() else {
            return;
        };
        if !page_stage::wanted("bar") {
            return;
        }
        let endless = LONG_PROBLEM.repeat(4);
        for (shade, name, problem) in [
            (Shade::Dark, "long", LONG_PROBLEM),
            (Shade::Light, "endless", &endless),
        ] {
            for spot in SPOTS {
                let mut stage = Stage::new("bar-look", shade);
                let (picture, ..) = drawn(&mut stage, spot, &mut failed(problem));
                let (height, place, side, _) = spot;
                picture
                    .save(out.join(format!("bar-{name}-{side:?}-{height}-{place}.png")))
                    .expect("the picture is written");
            }
        }
    }

    /** The bar and Dendri at moment `at`, on a plain desktop of `desktop` gray,
    as pixels `scale` to a point. `crop` is the part of the screen shown. */
    fn moment(look: &Look, at: f32, side: DockSide, crop: Rect, scale: f32) -> image::RgbaImage {
        let settings = UiSettings {
            dock_side: side,
            ..UiSettings::default()
        };
        let anchor = Dock::new(&settings).window_rect(&settings);
        let pose = dendri_mascot::Pose {
            hover: 0.0,
            ..dendri_mascot::Pose::still(dendri_mascot::Mood::Listening)
        };
        let palette = dendri_mascot::theme::palette(&look.theme.mascot);
        let (middle, half) = dendri_mascot::body(&pose, &palette);
        let body = (
            paint::mascot_point(anchor, middle),
            half * anchor.width() / dendri_mascot::DESIGN_SIZE,
        );
        let placement = place(anchor, side, true).window();
        let mut conversation = Conversation::default();
        let agent = AgentSettings {
            provider: "claude-cli".into(),
            model: "Sonnet".into(),
            ..AgentSettings::default()
        };
        let speech = SpeechSettings::default();
        let ctx = egui::Context::default();
        look.apply(&ctx);
        ctx.set_pixels_per_point(scale);
        let mut renderer = SoftwareRenderer::default();
        let mut bar = PromptBar::default();
        let mut picture = image::RgbaImage::default();
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let shift = placement.position.to_vec2();
                let here = Placement {
                    position: Pos2::ZERO,
                    content: placement.content.translate(shift),
                    ..placement
                };
                let shapes = dendri_mascot::draw(&pose, &palette);
                paint::mascot(ui.painter(), anchor, &shapes);
                let mut view = PromptView {
                    look,
                    conversation: &mut conversation,
                    agent: &agent,
                    mode: ControlMode::Ask,
                    stop_keys: "",
                    voice_hotkey: "",
                    show_glimpse: false,
                    setup_problem: None,
                    speech: &speech,
                    anchor,
                    body,
                    side,
                    screen: SCREEN,
                    width: 560.0,
                    reminders: &[],
                    tasks: &[],
                    drawings: false,
                    sketch: &Sketch::default(),
                    board: &Board::new(true),
                };
                let (mut hits, mut actions) = (Vec::new(), Vec::new());
                bar.contents(ui, &mut view, &here, at, false, &mut hits, &mut actions);
                let list = ui.layer_id();
                ui.ctx().graphics_mut(|graphics| {
                    let to_crop = egui::emath::TSTransform::from_translation(-crop.min.to_vec2());
                    graphics.entry(list).transform(to_crop);
                });
            });
            renderer.update(&output.textures_delta);
            output.textures_delta.clear();
            let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
            let size = (crop.size() * scale).round();
            let gray = match look.shade {
                Shade::Light => 236,
                Shade::Dark => 27,
            };
            picture = renderer.render(
                &shapes,
                output.pixels_per_point,
                size.x as u32,
                size.y as u32,
                [gray, gray, gray, 255],
            );
        }
        picture
    }

    /** Writes the moments of the buttons coming out of Dendri, to look over by
    eye. Run it with `DENDRI_SNAPSHOT_DIR` set to a folder and `--ignored`. */
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_the_buttons_coming_out_for_a_look() {
        let Some(out) = page_stage::picture_folder() else {
            return;
        };
        const MOMENTS: usize = 17;
        for (name, shade, side) in [
            ("dark-right", Shade::Dark, DockSide::Right),
            ("light-left", Shade::Light, DockSide::Left),
        ] {
            if !page_stage::wanted(name) {
                continue;
            }
            let look = Look::built_in(shade);
            let settings = UiSettings {
                dock_side: side,
                ..UiSettings::default()
            };
            let anchor = Dock::new(&settings).window_rect(&settings);
            let mut crop = anchor.expand2(Vec2::new(6.0, 0.0));
            match side {
                DockSide::Right => crop.min.x -= 420.0,
                DockSide::Left => crop.max.x += 620.0,
            }
            for step in 0..=MOMENTS {
                let at = step as f32 / MOMENTS as f32;
                moment(&look, at, side, crop, 2.0)
                    .save(out.join(format!("{name}-{step:02}.png")))
                    .expect("the picture is saved");
            }
        }
    }
}
