// Version, screen-capture protection status and where Dendri keeps its files.
use dendri_core::i18n::t;
use egui::{RichText, Ui};

use crate::look::color;
use crate::page::{fold_card, Command, Page, PageContext};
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
        ui.add_space(look.theme.spacing.normal);
        ui.horizontal_wrapped(|ui| {
            if widgets::pill_button(ui, look, "Show the welcome", Some("sparkle"), Tone::Raised)
                .clicked()
            {
                page.command(Command::ShowWelcome);
            }
        });
    });

    ui.add_space(look.theme.spacing.loose);
    fold_card(ui, page, "about.files", "Files", "", true, |ui, page| {
        ui.add_space(look.theme.spacing.tight);
        let paths = page.paths;
        for (label, path) in [
            ("Settings", paths.settings_file()),
            ("Theme overrides", paths.theme_file()),
            ("Logs", paths.log_dir()),
        ] {
            ui.add_space(look.theme.spacing.tight);
            ui.label(RichText::new(t(label)).strong().color(look.ink()));
            widgets::path_row(ui, look, &path.display().to_string());
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::caption(
        ui,
        look,
        "Apache-2.0. The Dendri mascot and name are part of this project, not any other product.",
    );
}
