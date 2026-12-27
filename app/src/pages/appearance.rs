// Language, light or dark, motion, mascot size, renderer and the theme files.
use egui::{Slider, Ui};

use crate::page::{fold_card, Command, Page, PageContext};
use crate::shared_rows::{language_row, shade_row};
use crate::ui_settings::{RendererChoice, UiSettings};
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "appearance",
        title: "Appearance",
        icon: "palette",
        order: 50,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut settings: UiSettings = page.get();
    let before = settings.clone();

    fold_card(
        ui,
        page,
        "appearance.look-and-feel",
        "Look and feel",
        "",
        true,
        |ui, _page| {
            ui.add_space(look.theme.spacing.normal);
            shade_row(ui, look, &mut settings);
            language_row(ui, look, &mut settings);
            widgets::setting_row(
                ui,
                look,
                "Reduce motion",
                "Stops looping animations and makes changes instant.",
                |ui| widgets::toggle(ui, look, &mut settings.reduce_motion),
            );
            widgets::setting_row(ui, look, "Mascot size", "", |ui| {
                ui.add(
                    Slider::new(&mut settings.mascot_size, 56.0..=140.0)
                        .suffix(" pt")
                        .step_by(2.0),
                )
            });
            widgets::setting_row(ui, look, "Prompt bar width", "", |ui| {
                ui.add(
                    Slider::new(&mut settings.prompt_width, 420.0..=900.0)
                        .suffix(" pt")
                        .step_by(10.0),
                )
            });
            widgets::setting_row(
            ui,
            look,
            "Renderer",
            "Takes effect after a restart. wgpu keeps everything around Dendri see-through; OpenGL is for GPUs wgpu cannot start on.",
            |ui| {
                widgets::segmented(
                    ui,
                    look,
                    &mut settings.renderer,
                    &[
                        (RendererChoice::Glow, "OpenGL"),
                        (RendererChoice::Wgpu, "wgpu"),
                    ],
                )
            },
        );
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "appearance.colors",
        "Colors",
        "",
        true,
        |ui, page| {
            widgets::caption(
            ui,
            look,
            "Every color, radius and timing comes from one theme file. Put your changes in this file; keys you leave out keep their defaults. A theme-dark.toml beside it changes the dark look alone.",
        );
            ui.add_space(look.theme.spacing.tight);
            let theme_file = page.paths.theme_file();
            ui.label(
                egui::RichText::new(theme_file.display().to_string())
                    .monospace()
                    .color(look.ink_soft()),
            );
            ui.horizontal(|ui| {
                if widgets::pill_button(ui, look, "Copy path", Some("copy"), Tone::Raised).clicked()
                {
                    ui.ctx().copy_text(theme_file.display().to_string());
                }
                if widgets::pill_button(ui, look, "Reload theme", Some("refresh"), Tone::Raised)
                    .clicked()
                {
                    page.command(Command::ReloadLook);
                }
            });
        },
    );

    if settings != before {
        let motion_changed = settings.reduce_motion != before.reduce_motion;
        page.update::<UiSettings>(|stored| *stored = settings);
        if motion_changed {
            page.command(Command::ReloadLook);
        }
    }
}
