/*!
    The welcome window a new user sees first: pick a look and language, connect
    an AI, choose whether Dendri asks before it acts, and learn the shortcuts.
    Its steps are a table, so adding one is adding an entry. It can be opened
    again from Settings, About.
*/

use dendri_agent::{ControlMode, ControlSettings};
use dendri_core::i18n::t;
use dendri_core::tr;
use egui::{
    Align, Layout, Pos2, Rect, RichText, Ui, UiBuilder, Vec2, ViewportBuilder, ViewportCommand,
    ViewportId,
};

use crate::look::{color, Look};
use crate::page::{Command, PageContext};
use crate::panel;
use crate::settings_window::window_icon;
use crate::shared_rows::{language_row, model_choice, shade_row};
use crate::ui_settings::{Setup, UiSettings};
use crate::widgets::{self, Tone};

const SIZE: Vec2 = Vec2::new(620.0, 600.0);
const MIN_SIZE: Vec2 = Vec2::new(520.0, 420.0);
/// Side of the mascot above the first step.
const MASCOT: f32 = 120.0;
/// Room at the bottom for the buttons.
const FOOTER: f32 = 56.0;
/// Radius of a dot that shows how far along the steps are.
const DOT: f32 = 4.0;

/// One screen of the welcome.
struct Step {
    title: &'static str,
    detail: &'static str,
    show: fn(&mut Ui, &mut PageContext<'_>),
}

const STEPS: &[Step] = &[
    Step {
        title: "Hi, I'm Dendri",
        detail: "Tell me what you need, and I click, type and open things for you.",
        show: hello,
    },
    Step {
        title: "Connect your AI",
        detail: "Use a plan you already have through its program, your own API key, or a model that runs on this computer.",
        show: connect,
    },
    Step {
        title: "Should I ask first?",
        detail: "You can change this any time in Settings, Control.",
        show: permission,
    },
    Step {
        title: "Good to know",
        detail: "Everything here is also in Settings.",
        show: good_to_know,
    },
];

#[derive(Default)]
pub struct WelcomeWindow {
    pub open: bool,
    step: usize,
    focus_pending: bool,
}

impl WelcomeWindow {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("dendri-welcome")
    }

    /// Opens the window at its first step.
    pub fn show_window(&mut self) {
        *self = Self {
            open: true,
            step: 0,
            focus_pending: true,
        };
    }

    /// Shows the window, centered on a screen of `screen` points, while it is open.
    pub fn show(&mut self, ctx: &egui::Context, page: &mut PageContext<'_>, screen: Vec2) {
        if !self.open {
            return;
        }
        let size = panel::fitted(SIZE, MIN_SIZE, screen);
        let position = ((screen - size) / 2.0).max(Vec2::ZERO).to_pos2();
        let builder = ViewportBuilder::default()
            .with_title("Welcome to Dendri")
            .with_icon(window_icon())
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(position.round());
        let focus = std::mem::take(&mut self.focus_pending);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _class| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                self.finish(page);
                return;
            }
            self.frame(ui, page);
        });
    }

    /// Closes the window for good; the user has seen it, however far they went.
    fn finish(&mut self, page: &mut PageContext<'_>) {
        self.open = false;
        if page.get::<UiSettings>().setup == Setup::Pending {
            page.update::<UiSettings>(|settings| settings.setup = Setup::Done);
        }
    }

    fn frame(&mut self, ui: &mut Ui, page: &mut PageContext<'_>) {
        let look = page.look;
        let full = ui.max_rect();
        panel::backdrop(ui, look);
        let title = Rect::from_min_size(full.min, Vec2::new(full.width(), panel::TITLE_HEIGHT));
        if panel::title_bar(ui, look, title, t("Welcome")) {
            self.finish(page);
            return;
        }
        let body = Rect::from_min_max(Pos2::new(full.left(), title.bottom()), full.max)
            .shrink(look.theme.spacing.window_padding);
        let content = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - FOOTER));
        let Some(step) = STEPS.get(self.step) else {
            self.finish(page);
            return;
        };
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                if self.step == 0 {
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), MASCOT),
                        egui::Sense::hover(),
                    );
                    let mascot = Rect::from_center_size(rect.center(), Vec2::splat(MASCOT));
                    panel::paint_mascot(ui, look, mascot);
                    ui.add_space(look.theme.spacing.normal);
                }
                let align = if self.step == 0 {
                    Align::Center
                } else {
                    Align::Min
                };
                ui.with_layout(Layout::top_down(align), |ui| {
                    ui.label(
                        RichText::new(t(step.title))
                            .size(look.theme.type_scale.display)
                            .strong()
                            .color(look.ink()),
                    );
                    widgets::caption(ui, look, step.detail);
                });
                ui.add_space(look.theme.spacing.loose);
                let spec = widgets::ScrollSpec {
                    id_salt: step.title,
                    max_height: f32::INFINITY,
                    stick_to_bottom: false,
                };
                widgets::scroll(ui, look, &spec, |ui| (step.show)(ui, page));
            },
        );
        let footer = Rect::from_min_max(Pos2::new(body.left(), content.bottom()), body.max);
        self.footer(ui, page, footer);
    }

    /// Back, how far along this is, and Next.
    fn footer(&mut self, ui: &mut Ui, page: &mut PageContext<'_>, rect: Rect) {
        let look = page.look;
        dots(ui, look, rect.center(), self.step);
        let last = self.step + 1 == STEPS.len();
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.horizontal_centered(|ui| {
                if self.step > 0
                    && widgets::pill_button(ui, look, "Back", None, Tone::Ghost).clicked()
                {
                    self.step -= 1;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if last { "Start using Dendri" } else { "Next" };
                    if widgets::pill_button(ui, look, label, None, Tone::Accent).clicked() {
                        if last {
                            self.finish(page);
                            page.command(Command::OpenPrompt);
                        } else {
                            self.step += 1;
                        }
                    }
                });
            });
        });
    }
}

/// One dot for each step, the current one in the accent color.
fn dots(ui: &Ui, look: &Look, center: Pos2, current: usize) {
    let gap = DOT * 4.0;
    let first = center.x - gap * (STEPS.len() - 1) as f32 / 2.0;
    for step in 0..STEPS.len() {
        let fill = if step == current {
            look.accent()
        } else {
            color(look.theme.palette.ink_faint)
        };
        ui.painter()
            .circle_filled(Pos2::new(first + gap * step as f32, center.y), DOT, fill);
    }
}

fn hello(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut settings: UiSettings = page.get();
    let before = settings.clone();
    widgets::card(ui, look, |ui| {
        shade_row(ui, look, &mut settings);
        language_row(ui, look, &mut settings);
    });
    if settings != before {
        page.update::<UiSettings>(|stored| *stored = settings);
    }
}

fn connect(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Have an API key?");
        ui.add_space(look.theme.spacing.tight);
        if widgets::pill_button(ui, look, "Add my API key", Some("key"), Tone::Raised).clicked() {
            page.command(Command::OpenPage("keys"));
        }
    });
    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Or pick a model from what is on this computer");
        model_choice(ui, page);
    });
}

fn permission(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mode = page.get::<ControlSettings>().mode;
    let choices = [
        (
            ControlMode::Ask,
            "shield",
            "Ask me first",
            "I wait for your yes before each click, keystroke, app or command. Best while you get to know me.",
        ),
        (
            ControlMode::Autonomous,
            "cursor",
            "Full control",
            "I do the whole task on my own, terminal commands included. An orange banner shows while I work, and you can stop me at any moment.",
        ),
    ];
    for (choice, icon, title, detail) in choices {
        if widgets::choice_card(ui, look, icon, title, detail, mode == choice).clicked()
            && mode != choice
        {
            page.update::<ControlSettings>(|settings| settings.mode = choice);
            page.command(Command::ApplyControl);
        }
        ui.add_space(look.theme.spacing.normal);
    }
}

fn good_to_know(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let settings: UiSettings = page.get();
    let facts = [
        (
            "Ask me anything",
            tr!("Click me at the edge of the screen or press {}.", settings.summon_hotkey),
        ),
        (
            "Talk to me",
            tr!("Hold {} and speak; let go when you are done.", settings.voice_hotkey),
        ),
        (
            "Stop me",
            tr!("Press {}, or move your mouse.", settings.stop_keys()),
        ),
        (
            "Your privacy",
            t("What you ask and what I see on the screen while I work go to the AI you chose, and nowhere else. The rest stays on this computer. Settings, Privacy lists all of it.").to_owned(),
        ),
    ];
    widgets::card(ui, look, |ui| {
        for (title, detail) in facts {
            widgets::fact(ui, look, title, detail);
        }
    });
}

#[cfg(test)]
mod tests {
    use dendri_core::Shade;

    use super::*;
    use crate::page_stage::{self, Stage};

    #[test]
    fn closing_it_at_any_step_marks_the_setup_done() {
        for step in 0..STEPS.len() {
            let mut stage = Stage::new("welcome", Shade::Light);
            stage
                .settings
                .update(|settings: &mut UiSettings| settings.setup = Setup::Pending)
                .expect("the setup state is stored");
            let mut window = WelcomeWindow {
                open: true,
                step,
                focus_pending: false,
            };
            stage.run(SIZE, |ui, page| window.frame(ui, page));
            assert_eq!(stage.settings.get::<UiSettings>().setup, Setup::Pending);
            stage.run(SIZE, |_, page| window.finish(page));
            assert!(!window.open);
            assert_eq!(stage.settings.get::<UiSettings>().setup, Setup::Done);
        }
    }

    #[test]
    fn every_step_is_translated() {
        for language in dendri_core::i18n::languages().iter().skip(1) {
            let mut stage = Stage::new("welcome-words", Shade::Light);
            stage.fill_catalog();
            for step in 0..STEPS.len() {
                let mut window = WelcomeWindow {
                    open: true,
                    step,
                    focus_pending: false,
                };
                let missing = dendri_core::i18n::missing_in(language.code, || {
                    stage.run(SIZE, |ui, page| window.frame(ui, page));
                });
                assert!(
                    missing.is_empty(),
                    "{} has no words for: {missing:#?}",
                    language.code
                );
            }
        }
    }

    /// Writes each step as a picture; see `page_stage::picture_folder`.
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_the_welcome_for_a_look() {
        let Some(out) = page_stage::picture_folder() else {
            return;
        };
        if !page_stage::wanted("welcome") {
            return;
        }
        for (shade, language) in [
            (Shade::Light, "en"),
            (Shade::Dark, "en"),
            (Shade::Light, "fil"),
        ] {
            let mut stage = Stage::new("welcome-look", shade);
            stage.fill_catalog();
            for step in 0..STEPS.len() {
                let mut window = WelcomeWindow {
                    open: true,
                    step,
                    focus_pending: false,
                };
                let picture = dendri_core::i18n::in_language(language, || {
                    stage.picture(SIZE, 1.0, |ui, page| window.frame(ui, page))
                });
                picture
                    .save(out.join(format!("welcome-{step}-{shade:?}-{language}.png")))
                    .expect("the picture is written");
            }
        }
    }
}
