/*!
    The prompt bar: a floating card beside Ion with a text field, the model
    picker, a settings button and send. While a task runs it shows the steps,
    any action waiting for a yes, the reply, and a banner when Axon is driving
    without asking.
*/

use axon_agent::{AgentSettings, ControlMode};
use egui::{
    Align, Key, Layout, Pos2, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};

use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::picker::{self, Choice};
use crate::state::{Conversation, ModelCatalog, StepState};
use crate::ui_settings::DockSide;
use crate::widgets::{self, Tone};

/// Transparent room around the card so its shadow is not cut off.
const SHADOW_ROOM: f32 = 26.0;
/// Space between Ion and the bar.
const GAP: f32 = 2.0;
const MIN_HEIGHT: f32 = 80.0;
/// Height of the input row; the send button sets it.
const ROW_HEIGHT: f32 = 44.0;
const PICKER_HEIGHT: f32 = 320.0;
const REPLY_HEIGHT: f32 = 260.0;
const VISIBLE_STEPS: usize = 6;

/// What the user did in the bar.
pub enum PromptAction {
    Send,
    Stop,
    OpenSettings,
    Close,
    Choose(Choice),
    Answer(bool),
}

/// What the bar shows this frame.
pub struct PromptView<'a> {
    pub look: &'a Look,
    pub conversation: &'a mut Conversation,
    pub catalog: &'a ModelCatalog,
    pub agent: &'a AgentSettings,
    pub mode: ControlMode,
    pub stop_hotkey: &'a str,
    /// Ion's window and side, to sit beside it.
    pub anchor: Rect,
    pub side: DockSide,
    pub screen: Vec2,
    pub width: f32,
}

pub struct PromptBar {
    pub open: bool,
    picker_open: bool,
    height: f32,
    focus_pending: bool,
}

impl Default for PromptBar {
    fn default() -> Self {
        Self {
            open: false,
            picker_open: false,
            height: MIN_HEIGHT + SHADOW_ROOM * 2.0,
            focus_pending: false,
        }
    }
}

impl PromptBar {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("axon-prompt-bar")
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
        let width = view.width + SHADOW_ROOM * 2.0;
        let position = self.position(&view, width);
        let builder = ViewportBuilder::default()
            .with_title("Axon")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_taskbar(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size([width, self.height])
            .with_position(position);
        let focus = std::mem::take(&mut self.focus_pending);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _class| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                actions.push(PromptAction::Close);
            }
            /* The card may lay out taller than the window. Its measured height
            sizes the window on the next frame, so the picker and replies can grow. */
            let tallest = (view.screen.y - SHADOW_ROOM * 2.0).max(MIN_HEIGHT);
            let card_area = Rect::from_min_size(
                ui.max_rect().min + Vec2::splat(SHADOW_ROOM),
                Vec2::new(ui.max_rect().width() - SHADOW_ROOM * 2.0, tallest),
            );
            let inner = ui.scope_builder(UiBuilder::new().max_rect(card_area), |ui| {
                let look = view.look;
                widgets::card(ui, look, |ui| {
                    self.contents(ui, &mut view, focus, &mut actions)
                })
            });
            let wanted = (inner.inner.response.rect.height() + SHADOW_ROOM * 2.0).max(MIN_HEIGHT);
            if (wanted - self.height).abs() > 0.5 {
                self.height = wanted.ceil();
                ui.ctx().request_repaint();
            }
        });
        actions
    }

    /// Beside Ion, on the side facing the middle of the screen, kept on screen.
    fn position(&self, view: &PromptView<'_>, width: f32) -> Pos2 {
        let x = match view.side {
            DockSide::Right => view.anchor.left() - width - GAP + SHADOW_ROOM,
            DockSide::Left => view.anchor.right() + GAP - SHADOW_ROOM,
        };
        let top = view.anchor.center().y - SHADOW_ROOM - 34.0;
        let bottom_limit = (view.screen.y - self.height).max(0.0);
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
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        let running = view.conversation.is_running();
        self.input_row(ui, view, focus, running, actions);

        if self.picker_open {
            ui.add_space(look.theme.spacing.normal);
            ui.separator();
            ScrollArea::vertical()
                .max_height(PICKER_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if let Some(choice) = picker::model_list(ui, look, view.catalog, view.agent) {
                        actions.push(PromptAction::Choose(choice));
                        self.picker_open = false;
                    }
                });
        }
        if running && view.mode == ControlMode::Autonomous {
            ui.add_space(look.theme.spacing.normal);
            driving_banner(ui, look, view.stop_hotkey);
        }
        if let Some(approval) = &view.conversation.approval {
            ui.add_space(look.theme.spacing.normal);
            let summary = approval.request.summary.clone();
            if let Some(allowed) = approval_card(ui, look, &summary) {
                actions.push(PromptAction::Answer(allowed));
            }
        }
        steps(ui, look, view.conversation);
        output(ui, look, view.conversation);
        if view.agent.provider.is_empty() && !self.picker_open {
            ui.add_space(look.theme.spacing.tight);
            widgets::caption(ui, look, "Pick a model to start. Click the model button.");
        }
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            if self.picker_open {
                self.picker_open = false;
            } else {
                actions.push(PromptAction::Close);
            }
        }
    }

    fn input_row(
        &mut self,
        ui: &mut Ui,
        view: &mut PromptView<'_>,
        focus: bool,
        running: bool,
        actions: &mut Vec<PromptAction>,
    ) {
        let look = view.look;
        let label = model_label(view);
        let row = Vec2::new(ui.available_width(), ROW_HEIGHT);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            let (send_icon, send_tone, hint) = if running {
                ("stop", Tone::Dark, "Stop")
            } else {
                ("send", Tone::Accent, "Send")
            };
            if widgets::icon_button(ui, look, send_icon, 40.0, send_tone, running)
                .on_hover_text(hint)
                .clicked()
            {
                actions.push(if running {
                    PromptAction::Stop
                } else {
                    PromptAction::Send
                });
            }
            if widgets::icon_button(ui, look, "sliders", 34.0, Tone::Raised, false)
                .on_hover_text("Settings")
                .clicked()
            {
                actions.push(PromptAction::OpenSettings);
            }
            if widgets::chip(ui, look, "chip", &label, self.picker_open).clicked() {
                self.picker_open = !self.picker_open;
            }
            let edit = TextEdit::singleline(&mut view.conversation.draft)
                .id_salt("axon-prompt")
                .hint_text("Ask Axon to do something")
                .desired_width(f32::INFINITY);
            let field = widgets::text_field(ui, look, edit);
            if focus {
                field.request_focus();
            }
            let submitted = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if submitted && !running {
                actions.push(PromptAction::Send);
                field.request_focus();
            }
        });
    }
}

fn model_label(view: &PromptView<'_>) -> String {
    let agent = view.agent;
    if agent.provider.is_empty() || agent.model.is_empty() {
        return "Pick a model".into();
    }
    view.catalog
        .model_label(&agent.provider, &agent.model)
        .unwrap_or_else(|| agent.model.clone())
}

fn driving_banner(ui: &mut Ui, look: &Look, stop_hotkey: &str) {
    let driving = color(look.theme.palette.driving);
    egui::Frame::NONE
        .fill(driving.gamma_multiply(0.14))
        .stroke(egui::Stroke::new(1.0, driving.gamma_multiply(0.6)))
        .corner_radius(radius(look.theme.radius.control))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                let pulse = 0.6 + 0.4 * (look.clock(ui.ctx()) * 4.0).sin();
                crate::paint::glow(
                    ui.painter(),
                    rect.center(),
                    9.0,
                    driving.gamma_multiply(0.6 * pulse),
                );
                ui.painter().circle_filled(rect.center(), 4.0, driving);
                ui.label(
                    RichText::new(format!(
                        "Axon is driving. Move your mouse or press {stop_hotkey} to take over."
                    ))
                    .color(look.ink())
                    .strong(),
                );
            });
        });
    if !look.reduce_motion {
        ui.ctx().request_repaint();
    }
}

/// The yes-or-no card for one action. Returns the answer once given.
fn approval_card(ui: &mut Ui, look: &Look, summary: &str) -> Option<bool> {
    let mut answer = None;
    egui::Frame::NONE
        .fill(color(look.theme.palette.surface_sunken))
        .corner_radius(radius(look.theme.radius.control))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Axon wants to")
                    .color(look.ink_soft())
                    .small(),
            );
            ui.label(RichText::new(summary).color(look.ink()).strong());
            ui.add_space(look.theme.spacing.tight);
            ui.horizontal(|ui| {
                if widgets::pill_button(ui, look, "Allow", Some("check"), Tone::Accent).clicked() {
                    answer = Some(true);
                }
                if widgets::pill_button(ui, look, "Decline", Some("close"), Tone::Raised).clicked()
                {
                    answer = Some(false);
                }
            });
        });
    answer
}

fn steps(ui: &mut Ui, look: &Look, conversation: &Conversation) {
    if conversation.steps.is_empty() {
        return;
    }
    ui.add_space(look.theme.spacing.normal);
    let hidden = conversation.steps.len().saturating_sub(VISIBLE_STEPS);
    if hidden > 0 {
        widgets::caption(ui, look, format!("{hidden} earlier steps"));
    }
    let time = look.clock(ui.ctx());
    for step in conversation.steps.iter().skip(hidden) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            let (icon_id, tint, active) = match &step.state {
                StepState::Running => ("refresh", look.accent(), 1.0),
                StepState::Done => ("check", color(look.theme.palette.success), 1.0),
                StepState::Failed(_) => ("close", color(look.theme.palette.danger), 0.0),
            };
            let frame = IconFrame {
                rect,
                color: tint,
                accent: tint,
                hover: 0.0,
                press: 0.0,
                active,
                time,
            };
            icon::paint(ui.painter(), icon_id, &frame);
            let text = RichText::new(&step.summary).color(look.ink());
            let label = ui.label(text);
            if let StepState::Failed(detail) = &step.state {
                label.on_hover_text(detail);
            }
        });
        if step.state == StepState::Running && !look.reduce_motion {
            ui.ctx().request_repaint();
        }
    }
}

fn output(ui: &mut Ui, look: &Look, conversation: &Conversation) {
    for note in &conversation.notes {
        widgets::caption(ui, look, note.as_str());
    }
    if conversation.is_running() && conversation.reply.is_empty() && conversation.approval.is_none()
    {
        ui.add_space(look.theme.spacing.tight);
        ui.horizontal(|ui| {
            ui.spinner();
            widgets::caption(ui, look, "Thinking");
        });
    }
    if !conversation.reply.trim().is_empty() {
        ui.add_space(look.theme.spacing.normal);
        ScrollArea::vertical()
            .max_height(REPLY_HEIGHT)
            .auto_shrink([false, true])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(conversation.reply.trim()).color(look.ink()))
                        .selectable(true)
                        .wrap(),
                );
            });
    }
    if let Some(error) = &conversation.error {
        ui.add_space(look.theme.spacing.tight);
        ui.label(RichText::new(error).color(color(look.theme.palette.danger)));
    }
}
