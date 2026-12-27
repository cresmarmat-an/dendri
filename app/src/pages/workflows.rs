// Tasks the user saved to run again with new details.
use dendri_agent::plans::{said, timing};
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::when;
use egui::{RichText, TextEdit, Ui};

use crate::activity::Source;
use crate::look::{color, Look};
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};
use crate::workflows::{Part, Schedule, Workflow, WorkflowSettings};

/// Where a new workflow's request and time are kept while they are typed.
const NEW_REQUEST: &str = "workflow-new-request";
const NEW_TIME: &str = "workflow-new-time";
/// Room for a time in words.
const TIME_WIDTH: f32 = 190.0;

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
            "Tasks to run again with a click, or by themselves on a schedule. When the same kind of task works twice, Dendri offers to save it too.",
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

    ui.add_space(look.theme.spacing.loose);
    write_one(ui, page, &mut settings);

    if settings.saved.is_empty() {
        ui.add_space(look.theme.spacing.loose);
        widgets::card(ui, look, |ui| {
            widgets::caption(ui, look, "No saved workflows yet.");
        });
    }

    let now = when::now();
    let new_id = settings.new_id(now);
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
            ui.add_space(look.theme.spacing.tight);
            schedule_rows(ui, look, index, &mut workflow.schedule, new_id);
            ui.add_space(look.theme.spacing.normal);
            ui.horizontal(|ui| {
                if widgets::pill_button(ui, look, "Run", Some("send"), Tone::Accent).clicked() {
                    page.command(Command::RunWorkflow(Box::new(
                        workflow.task(&fill, Source::Workflow),
                    )));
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

/// A card to write a workflow by hand, with a time when it should run by itself.
fn write_one(ui: &mut Ui, page: &mut PageContext<'_>, settings: &mut WorkflowSettings) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Write a workflow");
        let mut request: String = scratch(ui, NEW_REQUEST);
        let mut time: String = scratch(ui, NEW_TIME);
        ui.add_space(look.theme.spacing.tight);
        widgets::text_field(
            ui,
            look,
            TextEdit::singleline(&mut request).hint_text(t("Sort my Downloads folder by type")),
        );
        let now = when::now();
        let timing = said::time(&time, now);
        let unclear = !time.trim().is_empty() && timing.is_none();
        widgets::setting_row(
            ui,
            look,
            "When",
            "Leave it empty to run it yourself.",
            |ui| time_field(ui, look, &mut time),
        );
        if unclear {
            unclear_time(ui, look);
        }
        ui.add_space(look.theme.spacing.normal);
        let add = widgets::pill_button(ui, look, "Add", Some("plus"), Tone::Accent);
        if add.clicked() && !request.trim().is_empty() && !unclear {
            let workflow = Workflow::written(request.trim());
            match timing {
                Some(timing) => {
                    settings.plan(workflow, timing, true, now);
                }
                None => settings.saved.push(workflow),
            }
            request.clear();
            time.clear();
        }
        set_scratch(ui, NEW_REQUEST, request);
        set_scratch(ui, NEW_TIME, time);
    });
}

/// When a saved workflow runs by itself, or a field to say when it should.
fn schedule_rows(
    ui: &mut Ui,
    look: &Look,
    index: usize,
    schedule: &mut Option<Schedule>,
    new_id: u64,
) {
    let now = when::now();
    let Some(planned) = schedule else {
        let key = format!("workflow-time-{index}");
        let mut time: String = scratch(ui, &key);
        let timing = said::time(&time, now);
        let mut set = false;
        widgets::setting_row(
            ui,
            look,
            "Run by itself",
            "Write when, and Dendri asks first each time.",
            |ui| {
                if timing.is_some() {
                    set =
                        widgets::pill_button(ui, look, "Set", Some("tick"), Tone::Accent).clicked();
                }
                time_field(ui, look, &mut time)
            },
        );
        if !time.trim().is_empty() && timing.is_none() {
            unclear_time(ui, look);
        }
        if let Some(timing) = timing.filter(|_| set) {
            *schedule = Some(Schedule::new(new_id, timing, true, now));
            time.clear();
        }
        set_scratch(ui, &key, time);
        return;
    };
    let today = now.date();
    let mut on = planned.on;
    let mut cleared = false;
    let often = timing::in_words(&planned.timing, today);
    let detail = match planned.next.filter(|_| planned.on) {
        Some(next) if planned.timing.repeats() => {
            tr!("{}. Next: {}.", often, when::moment(next, today))
        }
        Some(_) => often,
        None => tr!("{}. It is off.", often),
    };
    widgets::setting_row(ui, look, "Run by itself", detail, |ui| {
        widgets::toggle(ui, look, &mut on);
        let clear = widgets::icon_button(ui, look, "trash", 28.0, Tone::Ghost, false);
        cleared = clear.on_hover_text(t("Take the time away")).clicked();
    });
    widgets::setting_row(
        ui,
        look,
        "Ask me first",
        "Off, it starts when you have left the computer alone for a minute.",
        |ui| widgets::toggle(ui, look, &mut planned.ask_first),
    );
    if on != planned.on {
        planned.switch(on, now);
    }
    if cleared {
        *schedule = None;
    }
}

fn time_field(ui: &mut Ui, look: &Look, time: &mut String) -> egui::Response {
    widgets::text_field(
        ui,
        look,
        TextEdit::singleline(time)
            .desired_width(TIME_WIDTH)
            .hint_text(t("every Friday at 5 PM")),
    )
}

fn unclear_time(ui: &mut Ui, look: &Look) {
    ui.label(
        RichText::new(t(
            "Dendri does not understand that time. Try \"every day at 9 AM\" or \"tomorrow at 3 PM\".",
        ))
        .color(color(look.theme.palette.danger)),
    );
}
