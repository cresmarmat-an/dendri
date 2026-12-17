/*!
    The prompt bar, beside Dendri with nothing behind it: one row with the text
    field, the model chip, send and the voice toggle, and under it the
    activity feed as separate bubbles. The window itself is clear, and clicks
    on its empty parts fall through to whatever is underneath.
*/

use dendri_agent::{AgentSettings, ControlMode};
use egui::{
    Align, Color32, Key, Layout, Pos2, Rect, TextEdit, Ui, UiBuilder, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId, WindowLevel,
};

use crate::feed::{FeedMemory, FeedView};
use crate::look::Look;
use crate::paint;
use crate::picker::{self, Choice, Picked};
use crate::state::{Conversation, ModelCatalog, VoiceState};
use crate::ui_settings::DockSide;
use crate::widgets::{self, Tone};

/// Space between Dendri and the bar.
const GAP: f32 = 2.0;
/// Height of the row; every control in it shares this height.
const ROW_HEIGHT: f32 = 36.0;
const PICKER_HEIGHT: f32 = 300.0;
/// The model chip shows at most this many characters of the model's name.
const CHIP_CHARS: usize = 18;
/// How often the bar looks at the cursor while clicks pass through it.
const PASSTHROUGH_POLL: std::time::Duration = std::time::Duration::from_millis(60);
/// Points around each control that still count as the control for clicks.
const HIT_SLOP: f32 = 4.0;

/// What the user did in the bar.
pub enum PromptAction {
    Send,
    Stop,
    OpenSettings,
    Close,
    Choose(Choice),
    Answer(bool),
    /// Asks every provider for its status and models again.
    LookAgain,
    ToggleVoice,
    /// Opens a Windows settings page that fixes voice.
    FixVoice(&'static str),
    DismissVoice,
}

/// What the bar shows this frame.
pub struct PromptView<'a> {
    pub look: &'a Look,
    pub conversation: &'a mut Conversation,
    pub catalog: &'a ModelCatalog,
    pub agent: &'a AgentSettings,
    pub mode: ControlMode,
    pub stop_hotkey: &'a str,
    pub voice_hotkey: &'a str,
    /// Dendri's window and side, to sit beside it.
    pub anchor: Rect,
    pub side: DockSide,
    pub screen: Vec2,
    pub width: f32,
}

#[derive(Default)]
pub struct PromptBar {
    pub open: bool,
    picker_open: bool,
    /// The content's measured height; the window adds shadow room around it.
    content_height: f32,
    focus_pending: bool,
    passthrough: bool,
    feed: FeedMemory,
}

/// Transparent room around everything so shadows fade out before the window edge.
fn shadow_room(look: &Look) -> f32 {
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
        self.open = true;
        self.focus_pending = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.picker_open = false;
    }

    /// Shows the bar's window when open and returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, mut view: PromptView<'_>) -> Vec<PromptAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        let room = shadow_room(view.look);
        let width = view.width + room * 2.0;
        let height = self.content_height.max(ROW_HEIGHT) + room * 2.0;
        let position = self.position(&view, width, height, room);
        let builder = ViewportBuilder::default()
            .with_title("Dendri")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_taskbar(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_mouse_passthrough(self.passthrough)
            .with_inner_size([width, height])
            .with_position(position);
        let focus = std::mem::take(&mut self.focus_pending);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _class| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                actions.push(PromptAction::Close);
            }
            /* The content may lay out taller than the window. Its measured height
            sizes the window on the next frame, so the feed and picker can grow. */
            let tallest = (view.screen.y - room * 2.0).max(ROW_HEIGHT);
            let area = Rect::from_min_size(
                ui.max_rect().min + Vec2::splat(room),
                Vec2::new(ui.max_rect().width() - room * 2.0, tallest),
            );
            let mut hits = Vec::new();
            let used = ui
                .scope_builder(
                    UiBuilder::new()
                        .max_rect(area)
                        .layout(Layout::top_down(side_align(view.side))),
                    |ui| self.contents(ui, &mut view, focus, &mut hits, &mut actions),
                )
                .response
                .rect;
            self.fit(ui.ctx(), width, used.height(), room);
            self.update_passthrough(ui.ctx(), &hits);
        });
        actions
    }

    /// Resizes the window to the content's height when it changes.
    fn fit(&mut self, ctx: &egui::Context, width: f32, used: f32, room: f32) {
        let wanted = used.max(ROW_HEIGHT).ceil();
        if (wanted - self.content_height).abs() > 0.5 {
            self.content_height = wanted;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                width,
                wanted + room * 2.0,
            )));
            ctx.request_repaint();
        }
    }

    /** Lets clicks fall through the clear parts of the window. The window gets no
    pointer events while they fall through, so the cursor is read from the system. */
    fn update_passthrough(&mut self, ctx: &egui::Context, hits: &[Rect]) {
        let over_content = cursor_in_window(ctx)
            .map(|cursor| hits.iter().any(|hit| hit.expand(HIT_SLOP).contains(cursor)));
        let holding = ctx.input(|input| input.pointer.any_down());
        // Without a system cursor reading the window keeps every click, as before.
        let passthrough = over_content == Some(false) && !holding;
        if passthrough != self.passthrough {
            self.passthrough = passthrough;
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(passthrough));
        }
        if self.passthrough {
            ctx.request_repaint_after(PASSTHROUGH_POLL);
        }
    }

    /// The row lines up with Dendri's middle, on the side facing the middle of the screen.
    fn position(&self, view: &PromptView<'_>, width: f32, height: f32, room: f32) -> Pos2 {
        let x = match view.side {
            DockSide::Right => view.anchor.left() - width - GAP + room,
            DockSide::Left => view.anchor.right() + GAP - room,
        };
        let top = view.anchor.center().y - room - ROW_HEIGHT / 2.0;
        let bottom_limit = (view.screen.y - height).max(0.0);
        let x_limit = (view.screen.x - width).max(0.0);
        Pos2::new(
            x.clamp(0.0, x_limit).round(),
            top.clamp(0.0, bottom_limit).round(),
        )
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        view: &mut PromptView<'_>,
        focus: bool,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        self.row(ui, view, focus, hits, actions);
        if self.picker_open {
            ui.add_space(look.theme.spacing.normal);
            self.picker(ui, view, hits, actions);
        }
        let feed_view = FeedView {
            look,
            conversation: &*view.conversation,
            mode: view.mode,
            stop_hotkey: view.stop_hotkey,
            voice_hotkey: view.voice_hotkey,
            needs_model: view.agent.provider.is_empty() && !self.picker_open,
        };
        self.feed.show(ui, &feed_view, hits, actions);
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            if self.picker_open {
                self.picker_open = false;
            } else {
                actions.push(PromptAction::Close);
            }
        }
    }

    /// Text field, model chip, send and voice, read from Dendri outward: voice sits nearest.
    fn row(
        &mut self,
        ui: &mut Ui,
        view: &mut PromptView<'_>,
        focus: bool,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        let running = view.conversation.is_running();
        let listening = view.conversation.voice == VoiceState::Listening;
        let label = chip_label(view);
        let direction = match view.side {
            DockSide::Right => Layout::right_to_left(Align::Center),
            DockSide::Left => Layout::left_to_right(Align::Center),
        };
        let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
        let row = ui.allocate_ui_with_layout(size, direction, |ui| {
            let voice = widgets::icon_button(
                ui,
                look,
                "mic",
                ROW_HEIGHT,
                voice_tone(listening),
                listening,
            );
            let live = if listening { 1.0 } else { 0.0 };
            widgets::ripples(ui, look, voice.rect.center(), ROW_HEIGHT / 2.0, live);
            let voice_hint = format!("Talk to Dendri. Click, or hold {}", view.voice_hotkey);
            if voice.on_hover_text(voice_hint).clicked() {
                actions.push(PromptAction::ToggleVoice);
            }
            let (send_icon, send_tone, hint) = if running {
                ("stop", Tone::Dark, "Stop")
            } else {
                ("send", Tone::Accent, "Send")
            };
            let send = widgets::icon_button(ui, look, send_icon, ROW_HEIGHT, send_tone, running);
            if send.on_hover_text(hint).clicked() {
                actions.push(if running {
                    PromptAction::Stop
                } else {
                    PromptAction::Send
                });
            }
            if widgets::chip(ui, look, "chip", &label, self.picker_open, ROW_HEIGHT)
                .on_hover_text("Choose the model")
                .clicked()
            {
                self.picker_open = !self.picker_open;
            }
            let hint_text = if listening {
                "Listening"
            } else {
                "Ask Dendri to do something"
            };
            let edit = TextEdit::singleline(&mut view.conversation.draft)
                .id_salt("dendri-prompt")
                .hint_text(hint_text);
            let field = widgets::field_pill(ui, look, ROW_HEIGHT, edit);
            if focus {
                field.request_focus();
            }
            let submitted = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if submitted && !running {
                actions.push(PromptAction::Send);
                field.request_focus();
            }
        });
        hits.push(row.response.rect);
    }

    /// The model list as a dropdown card under the row, with settings at its foot.
    fn picker(
        &mut self,
        ui: &mut Ui,
        view: &PromptView<'_>,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        let card = ui.scope_builder(
            UiBuilder::new().layout(Layout::top_down(Align::Min)),
            |ui| {
                widgets::card(ui, look, |ui| {
                    ui.set_width(ui.available_width());
                    let backdrop = card_backdrop(look, ui.max_rect());
                    let spec = widgets::ScrollSpec {
                        id_salt: "picker",
                        max_height: PICKER_HEIGHT,
                        stick_to_bottom: false,
                        backdrop: &backdrop,
                    };
                    let chosen = widgets::scroll(ui, look, &spec, |ui| {
                        picker::model_list(ui, look, view.catalog, view.agent)
                    });
                    ui.add_space(look.theme.spacing.tight);
                    let settings = widgets::pill_button(
                        ui,
                        look,
                        "Open settings",
                        Some("sliders"),
                        Tone::Ghost,
                    );
                    (chosen, settings.clicked())
                })
                .inner
            },
        );
        let (picked, open_settings) = card.inner;
        hits.push(card.response.rect);
        match picked {
            Some(Picked::Model(choice)) => {
                actions.push(PromptAction::Choose(choice));
                self.picker_open = false;
            }
            Some(Picked::LookAgain) => actions.push(PromptAction::LookAgain),
            None => {}
        }
        if open_settings {
            actions.push(PromptAction::OpenSettings);
            self.picker_open = false;
        }
    }
}

/// Bubbles and controls hug the side Dendri is on.
fn side_align(side: DockSide) -> Align {
    match side {
        DockSide::Right => Align::Max,
        DockSide::Left => Align::Min,
    }
}

fn voice_tone(listening: bool) -> Tone {
    if listening {
        Tone::Accent
    } else {
        Tone::Raised
    }
}

/// Where the system cursor is inside this window, in points.
fn cursor_in_window(ctx: &egui::Context) -> Option<Pos2> {
    let (x, y) = dendri_desktop::global_cursor()?;
    let (inner, scale) = ctx.input(|input| {
        let info = input.viewport();
        (info.inner_rect, info.native_pixels_per_point)
    });
    let inner = inner?;
    let scale = scale.unwrap_or(1.0).max(0.1);
    let cursor = Pos2::new(x as f32 / scale, y as f32 / scale);
    Some(cursor - inner.min.to_vec2())
}

/// The chosen model's name, cut short so the chip stays compact.
fn chip_label(view: &PromptView<'_>) -> String {
    let agent = view.agent;
    if agent.provider.is_empty() || agent.model.is_empty() {
        return "Pick a model".into();
    }
    let name = view
        .catalog
        .model_label(&agent.provider, &agent.model)
        .unwrap_or_else(|| agent.model.clone());
    shorten(&name, CHIP_CHARS)
}

/// Cuts `text` to `limit` characters, ending in an ellipsis when cut.
fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/** The card's color at a screen height, so scroll edges fade into it. `area`
is the card's content area; its padding is added back to reach the card edges. */
fn card_backdrop(look: &Look, area: Rect) -> impl Fn(f32) -> Color32 {
    let (top, bottom) = paint::card_colors(look);
    let padding = look.theme.spacing.loose;
    let (start, end) = (area.top() - padding, area.bottom() + padding);
    move |y: f32| {
        let t = ((y - start) / (end - start).max(1.0)).clamp(0.0, 1.0);
        top.lerp_to_gamma(bottom, t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_stay_whole() {
        assert_eq!(shorten("Opus 5.5", CHIP_CHARS), "Opus 5.5");
    }

    #[test]
    fn long_names_end_in_an_ellipsis_within_the_limit() {
        let cut = shorten("a very long model name indeed", 10);
        assert!(cut.chars().count() <= 10);
        assert!(cut.ends_with('\u{2026}'));
    }

    #[test]
    fn empty_names_stay_empty() {
        assert_eq!(shorten("", 4), "");
    }
}
