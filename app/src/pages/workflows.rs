// Tasks the user saved to run again with new details.
use dendri_core::i18n::t;
use dendri_core::tr;
use egui::{RichText, TextEdit, Ui};

use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};
use crate::workflows::{Part, WorkflowSettings};

pub fn register() -> Page {
    Page {
        id: "workflows",
        title: "Workflows",
        icon: "flow",
        order: 45,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut settings: WorkflowSettings = page.get();
    let before = settings.clone();

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Workflows");
        widgets::caption(
            ui,
            look,
            "When the same kind of task works twice, Dendri offers to save it. Fill in the blanks and run it again.",
        );
        ui.add_space(look.theme.spacing.normal);
        widgets::setting_row(
            ui,
            look,
            "Offer to save repeated tasks",
            "Dendri asks after a task works twice in the same way.",
            |ui| widgets::toggle(ui, look, &mut settings.offer),
        );
        if !settings.declined.is_empty() {
            widgets::setting_row(
                ui,
                look,
                "Tasks you said no to",
                tr!(
                    "{} kept out of the offers. Clear the list to be asked again.",
                    settings.declined.len()
                ),
                |ui| {
                    if widgets::pill_button(ui, look, "Clear", Some("refresh"), Tone::Raised)
                        .clicked()
                    {
                        settings.declined.clear();
                    }
                },
            );
        }
    });

    if settings.saved.is_empty() {
        ui.add_space(look.theme.spacing.loose);
        widgets::card(ui, look, |ui| {
            widgets::caption(ui, look, "No saved workflows yet.");
        });
    }

    let mut removed = None;
    for (index, workflow) in settings.saved.iter_mut().enumerate() {
        ui.add_space(look.theme.spacing.loose);
        widgets::card(ui, look, |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut workflow.name).hint_text(t("Name")),
            );
            ui.add_space(look.theme.spacing.tight);
            ui.label(RichText::new(workflow.shape()).color(look.ink_soft()));
            let key = format!("workflow-fill-{index}");
            let mut fill: Vec<String> = scratch(ui, &key);
            fill.resize(workflow.blanks(), String::new());
            let examples = workflow.parts.iter().filter_map(|part| match part {
                Part::Blank { example } => Some(example.as_str()),
                Part::Words(_) => None,
            });
            for (number, (blank, example)) in fill.iter_mut().zip(examples).enumerate() {
                ui.add_space(look.theme.spacing.tight);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("[{}]", number + 1)).color(look.ink()));
                    widgets::text_field(ui, look, TextEdit::singleline(blank).hint_text(example));
                });
            }
            ui.add_space(look.theme.spacing.normal);
            ui.horizontal(|ui| {
                if widgets::pill_button(ui, look, "Run", Some("send"), Tone::Accent).clicked() {
                    page.command(Command::RunWorkflow(workflow.prompt(&fill)));
                }
                if widgets::pill_button(ui, look, "Delete", Some("trash"), Tone::Danger).clicked() {
                    removed = Some(index);
                }
            });
            set_scratch(ui, &key, fill);
        });
    }
    if let Some(index) = removed {
        settings.saved.remove(index);
    }

    if settings != before {
        page.update::<WorkflowSettings>(|stored| *stored = settings);
    }
}
