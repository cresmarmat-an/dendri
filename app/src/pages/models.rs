// Which providers are installed, their live model lists, usage limits and CLI locations.
use std::time::SystemTime;

use dendri_agent::{AgentSettings, ProviderStatus, Thinking, Usage, UsageReading, UsageState};
use egui::{TextEdit, Ui};

use crate::page::{fold_card, scratch, set_scratch, Command, Page, PageContext};
use crate::picker::{self, Picked};
use crate::usage;
use crate::widgets::{self, Tone};

/// Room for the share used beside each meter, so the meters line up.
const USED_WIDTH: f32 = 84.0;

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
        let folds = page.get::<crate::ui_settings::UiSettings>().folds;
        match picker::model_list(ui, look, page.catalog, &agent, &folds) {
            Some(Picked::Model(choice)) => page.update::<AgentSettings>(|settings| {
                settings.provider = choice.provider;
                settings.model = choice.model;
            }),
            Some(Picked::LookAgain) => page.command(Command::RefreshModels),
            Some(Picked::Fold { key, open }) => {
                page.update::<crate::ui_settings::UiSettings>(|settings| {
                    settings.folds.insert(key, open);
                });
            }
            None => {}
        }
        thinking(ui, page, &agent);
    });

    usage_limits(ui, page);

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "models.where-your-clis-are",
        "Where your CLIs are",
        "",
        false,
        |ui, page| {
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
                .filter(|entry| entry.help.is_program)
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
                if widgets::pill_button(
                    ui,
                    look,
                    "Save and look again",
                    Some("refresh"),
                    Tone::Dark,
                )
                .clicked()
                {
                    page.update::<AgentSettings>(|settings| settings.cli_paths = cleaned);
                    page.command(Command::RebuildProviders);
                }
            }
        },
    );
}

/** How long the model thinks before each step. Every step is one turn of the
model, so this sets how quickly Dendri gets through a task. */
fn thinking(ui: &mut Ui, page: &mut PageContext<'_>, agent: &AgentSettings) {
    let look = page.look;
    let mut thinking = agent.thinking;
    widgets::setting_row(
        ui,
        look,
        "Thinking",
        "Quick answers fastest and suits desktop tasks. Thorough uses the program's own setting and can take much longer per step.",
        |ui| {
            widgets::segmented(
                ui,
                look,
                &mut thinking,
                &[
                    (Thinking::Quick, "Quick"),
                    (Thinking::Balanced, "Balanced"),
                    (Thinking::Thorough, "Thorough"),
                ],
            )
        },
    );
    if thinking != agent.thinking {
        page.update::<AgentSettings>(|settings| settings.thinking = thinking);
        // Programs started ahead of time were started with the old setting.
        page.command(Command::RebuildProviders);
    }
}

/** How much of each provider's usage limits is used, exactly as its program
reports it: Claude Code's `/usage` data, Codex's `/status` limits and
Antigravity's `/usage` panel, each asked live while this page is open, and
an API key's limits as they came with its last reply. Dendri also warns in
its bubbles and aloud when one gets close. */
fn usage_limits(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        ui.horizontal(|ui| {
            widgets::heading(ui, look, "Usage limits");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let checking = !page.catalog.checking.is_empty();
                if widgets::icon_button(ui, look, "refresh", 32.0, Tone::Raised, checking)
                    .on_hover_text("Check now")
                    .clicked()
                {
                    page.command(Command::CheckUsage);
                }
            });
        });
        widgets::caption(
            ui,
            look,
            "Read live from each program, the same numbers its own usage view shows. Dendri warns you when a limit is close or reached.",
        );
        let now = SystemTime::now();
        for entry in &page.catalog.entries {
            if matches!(entry.status, Some(ProviderStatus::Missing { .. })) {
                continue;
            }
            ui.add_space(look.theme.spacing.normal);
            let reported = page.catalog.usage.get(&entry.id);
            let checking = page.catalog.checking.contains(&entry.id);
            ui.label(egui::RichText::new(&entry.name).color(look.ink()).strong());
            widgets::caption(
                ui,
                look,
                usage::status_line(entry.help.usage, reported, checking, now),
            );
            let limits = reported
                .and_then(|reported| reported.reading.as_ref().ok())
                .map(UsageReading::limits)
                .unwrap_or_default();
            for limit in limits {
                limit_row(ui, look, limit, now);
            }
        }
    });
}

/// One limit: its name and reset on the left, a meter and the share used on the right.
fn limit_row(ui: &mut Ui, look: &crate::look::Look, limit: &Usage, now: SystemTime) {
    let palette = &look.theme.palette;
    let tint = match limit.state {
        UsageState::Fine => palette.accent,
        UsageState::Near => palette.warning,
        UsageState::Reached => palette.danger,
    };
    let title = usage::capitalized(&limit.limit);
    widgets::setting_row(ui, look, &title, &usage::reset_text(limit, now), |ui| {
        ui.add_sized(
            [USED_WIDTH, ui.spacing().interact_size.y],
            egui::Label::new(egui::RichText::new(usage::used_text(limit)).color(look.ink())),
        );
        widgets::meter(ui, look, limit.used, tint)
    });
}
