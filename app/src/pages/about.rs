// Version, screen-capture protection status and where Dendri keeps its files.
use egui::{RichText, Ui};

use crate::look::color;
use crate::page::{Page, PageContext};
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "about",
        title: "About",
        icon: "info",
        order: 90,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, concat!("Dendri ", env!("CARGO_PKG_VERSION")));
        widgets::caption(ui, look, "Talk to your computer. Dendri does the clicking.");
        ui.add_space(look.theme.spacing.normal);
        let palette = &look.theme.palette;
        if dendri_desktop::capture_exclusion_supported() {
            widgets::status_dot(
                ui,
                color(palette.success),
                "Dendri's windows are left out of every screenshot.",
            );
        } else {
            widgets::status_dot(
                ui,
                color(palette.warning),
                "This system cannot hide windows from capture, so Dendri hides its windows for a moment while it takes a screenshot.",
            );
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Files");
        ui.add_space(look.theme.spacing.tight);
        let paths = page.paths;
        for (label, path) in [
            ("Settings", paths.settings_file()),
            ("Theme overrides", paths.theme_file()),
            ("Logs", paths.log_dir()),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).strong().color(look.ink()));
                ui.label(
                    RichText::new(path.display().to_string())
                        .monospace()
                        .color(look.ink_soft()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, look, "copy", 28.0, Tone::Ghost, false)
                        .on_hover_text("Copy path")
                        .clicked()
                    {
                        ui.ctx().copy_text(path.display().to_string());
                    }
                });
            });
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::caption(
        ui,
        look,
        "Apache-2.0. The Dendri mascot and name are part of this project, not any other product.",
    );
}
