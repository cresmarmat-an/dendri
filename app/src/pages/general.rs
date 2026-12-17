// Shortcuts, where the mascot sits, and extra instructions for the model.
use axon_agent::AgentSettings;
use egui::{TextEdit, Ui};

use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::ui_settings::{DockSide, UiSettings};
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "general",
        title: "General",
        icon: "sparkle",
        order: 10,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut ui_settings: UiSettings = page.get();

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Shortcuts");
        widgets::caption(
            ui,
            look,
            "These work from any app. Write them like Ctrl+Alt+Space.",
        );
        ui.add_space(look.theme.spacing.normal);
        let mut summon: String = scratch(ui, "general.summon");
        let mut stop: String = scratch(ui, "general.stop");
        if summon.is_empty() {
            summon.clone_from(&ui_settings.summon_hotkey);
        }
        if stop.is_empty() {
            stop.clone_from(&ui_settings.stop_hotkey);
        }
        widgets::setting_row(ui, look, "Open the prompt bar", "", |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut summon).desired_width(180.0),
            )
        });
        widgets::setting_row(
            ui,
            look,
            "Stop Axon",
            "Ends the current task, even while Axon is clicking.",
            |ui| {
                widgets::text_field(
                    ui,
                    look,
                    TextEdit::singleline(&mut stop).desired_width(180.0),
                )
            },
        );
        let changed = summon != ui_settings.summon_hotkey || stop != ui_settings.stop_hotkey;
        set_scratch(ui, "general.summon", summon.clone());
        set_scratch(ui, "general.stop", stop.clone());
        if changed {
            ui.add_space(look.theme.spacing.tight);
            if widgets::pill_button(ui, look, "Use these shortcuts", Some("check"), Tone::Dark)
                .clicked()
            {
                match (crate::hotkeys::parse(&summon), crate::hotkeys::parse(&stop)) {
                    (Ok(_), Ok(_)) => {
                        page.update::<UiSettings>(|settings| {
                            settings.summon_hotkey = summon.trim().to_owned();
                            settings.stop_hotkey = stop.trim().to_owned();
                        });
                        page.command(Command::ApplyHotkeys);
                    }
                    (Err(problem), _) | (_, Err(problem)) => *page.notice = Some(problem),
                }
            }
        }
        for problem in page.hotkey_problems {
            ui.colored_label(crate::look::color(look.theme.palette.danger), problem);
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Mascot");
        ui.add_space(look.theme.spacing.normal);
        let mut side = ui_settings.dock_side;
        widgets::setting_row(
            ui,
            look,
            "Screen edge",
            "You can also drag Ion to either side.",
            |ui| {
                widgets::segmented(
                    ui,
                    look,
                    &mut side,
                    &[(DockSide::Left, "Left"), (DockSide::Right, "Right")],
                )
            },
        );
        let mut peek = ui_settings.peek_after_secs;
        widgets::setting_row(
            ui,
            look,
            "Tuck away after",
            "Seconds without use. 0 keeps Ion fully out.",
            |ui| {
                ui.add(
                    egui::Slider::new(&mut peek, 0.0..=60.0)
                        .suffix(" s")
                        .step_by(1.0),
                )
            },
        );
        if side != ui_settings.dock_side
            || (peek - ui_settings.peek_after_secs).abs() > f32::EPSILON
        {
            ui_settings.dock_side = side;
            ui_settings.peek_after_secs = peek;
            page.update::<UiSettings>(|settings| {
                settings.dock_side = side;
                settings.peek_after_secs = peek;
            });
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Your instructions");
        widgets::caption(
            ui,
            look,
            "Added to every task, such as how you like files named or which browser you use.",
        );
        ui.add_space(look.theme.spacing.normal);
        let mut agent: AgentSettings = page.get();
        let edit = TextEdit::multiline(&mut agent.custom_instructions)
            .desired_rows(4)
            .desired_width(f32::INFINITY);
        if widgets::text_field(ui, look, edit).changed() {
            let text = agent.custom_instructions.clone();
            page.update::<AgentSettings>(|settings| settings.custom_instructions = text);
        }
    });

    ui.add_space(look.theme.spacing.loose);
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Quit Axon", Some("close"), Tone::Raised).clicked() {
            page.command(Command::Quit);
        }
    });
}
