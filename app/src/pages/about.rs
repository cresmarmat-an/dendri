// Version, screen-capture protection status and where Dendri keeps its files.
use dendri_core::i18n::t;
use egui::{RichText, Ui};

use crate::look::color;
use crate::page::{fold_card, scratch, set_scratch, Command, Page, PageContext};
use crate::report;
use crate::widgets::{self, Tone};

/// Scratch key for the report while it is shown.
const REPORT_KEY: &str = "about.report";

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
        widgets::heading(ui, look, format!("Dendri {}", env!("CARGO_PKG_VERSION")));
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
    problem(ui, page);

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

/** Reporting a problem: the user copies the report, then writes and sends the
issue themselves. Dendri sends nothing. */
fn problem(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Report a problem");
        widgets::caption(
            ui,
            look,
            "Copy the report, open the page on GitHub, paste it there and say what happened. Nothing is sent until you send it, and anyone can read what you post there.",
        );
        ui.add_space(look.theme.spacing.normal);
        ui.horizontal_wrapped(|ui| {
            if widgets::pill_button(ui, look, "Copy the report", Some("copy"), Tone::Raised)
                .clicked()
            {
                ui.ctx().copy_text(report::text(page));
                *page.notice = Some("Copied. Paste it wherever you need help.".into());
            }
            if widgets::pill_button(ui, look, "Open GitHub", Some("send"), Tone::Raised).clicked() {
                if let Err(error) = dendri_desktop::launch::open(report::NEW_ISSUE) {
                    tracing::warn!(%error, "GitHub did not open");
                    *page.notice = Some("Windows could not open it.".into());
                }
            }
        });
        let kept: Option<String> = scratch(ui, REPORT_KEY);
        let (flip, _) = widgets::fold(
            ui,
            look,
            widgets::FoldHeading {
                key: REPORT_KEY,
                kind: widgets::FoldKind::List,
                title: "See what is in it".into(),
                detail: "".into(),
                open: kept.is_some(),
            },
            |_| {},
            |ui| {
                ui.label(
                    RichText::new(kept.as_deref().unwrap_or_default())
                        .monospace()
                        .size(look.theme.type_scale.small)
                        .color(look.ink_soft()),
                );
            },
        );
        if flip {
            let next = kept.is_none().then(|| report::text(page));
            set_scratch(ui, REPORT_KEY, next);
        }
    });
}
