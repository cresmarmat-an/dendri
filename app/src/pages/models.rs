// Which providers are installed, their live model lists, usage limits and CLI locations.
use std::time::SystemTime;

use dendri_agent::AgentSettings;
use egui::{TextEdit, Ui};

use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::picker::{self, Picked};
use crate::usage;
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "models",
        title: "Models",
        icon: "chip",
        order: 20,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let agent: AgentSettings = page.get();

    widgets::card(ui, look, |ui| {
        ui.horizontal(|ui| {
            widgets::heading(ui, look, "Model");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let loading = page
                    .catalog
                    .entries
                    .iter()
                    .any(|entry| entry.status.is_none());
                if widgets::icon_button(ui, look, "refresh", 32.0, Tone::Raised, loading)
                    .on_hover_text("Ask again")
                    .clicked()
                {
                    page.command(Command::RefreshModels);
                }
            });
        });
        widgets::caption(
            ui,
            look,
            "Only models your CLIs and API keys report are listed.",
        );
        if let Some(error) = page.bridge_error {
            ui.colored_label(
                crate::look::color(look.theme.palette.danger),
                format!("CLI agents cannot reach the computer tools: {error}"),
            );
        }
        match picker::model_list(ui, look, page.catalog, &agent) {
            Some(Picked::Model(choice)) => page.update::<AgentSettings>(|settings| {
                settings.provider = choice.provider;
                settings.model = choice.model;
            }),
            Some(Picked::LookAgain) => page.command(Command::RefreshModels),
            None => {}
        }
    });

    usage_limits(ui, page);

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Where your CLIs are");
        widgets::caption(
            ui,
            look,
            "Leave empty to find them on PATH. Fill in a full path if a CLI lives elsewhere.",
        );
        ui.add_space(look.theme.spacing.normal);
        let cli_entries: Vec<_> = page
            .catalog
            .entries
            .iter()
            .filter(|entry| !entry.id.starts_with("byok:"))
            .collect();
        let mut paths: std::collections::BTreeMap<String, String> = scratch(ui, "models.paths");
        if paths.is_empty() {
            paths.clone_from(&agent.cli_paths);
            for entry in &cli_entries {
                paths.entry(entry.id.clone()).or_default();
            }
        }
        for entry in &cli_entries {
            let value = paths.entry(entry.id.clone()).or_default();
            widgets::setting_row(ui, look, &entry.name, "", |ui| {
                widgets::text_field(
                    ui,
                    look,
                    TextEdit::singleline(value)
                        .hint_text("Found on PATH")
                        .desired_width(240.0),
                )
            });
        }
        let cleaned: std::collections::BTreeMap<String, String> = paths
            .iter()
            .filter(|(_, path)| !path.trim().is_empty())
            .map(|(id, path)| (id.clone(), path.trim().to_owned()))
            .collect();
        set_scratch(ui, "models.paths", paths);
        if cleaned != agent.cli_paths {
            ui.add_space(look.theme.spacing.tight);
            if widgets::pill_button(ui, look, "Save and look again", Some("refresh"), Tone::Dark)
                .clicked()
            {
                page.update::<AgentSettings>(|settings| settings.cli_paths = cleaned);
                page.command(Command::RebuildProviders);
            }
        }
    });
}

/** How much of each provider's usage limits is used, as the provider last
reported it. Dendri also warns in its bubbles and aloud when one gets close. */
fn usage_limits(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Usage limits");
        widgets::caption(
            ui,
            look,
            "What each program or API reports with its replies. Dendri warns you when a limit is close or reached.",
        );
        ui.add_space(look.theme.spacing.normal);
        let now = SystemTime::now();
        for entry in &page.catalog.entries {
            let line = usage::summary(
                entry.help.reports_usage,
                page.catalog.usage.get(&entry.id),
                now,
            );
            widgets::setting_row(ui, look, &entry.name, "", |ui| ui.label(line));
        }
    });
}
