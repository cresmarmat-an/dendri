// Whether Dendri asks before acting, and how it sees and drives the screen.
use dendri_agent::{ControlMode, ControlSettings};
use dendri_desktop::ImageFormat;
use egui::{Slider, Ui};

use crate::look::color;
use crate::page::{Command, Page, PageContext};
use crate::ui_settings::UiSettings;
use crate::widgets;

pub fn register() -> Page {
    Page {
        id: "control",
        title: "Control",
        icon: "cursor",
        order: 40,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut control: ControlSettings = page.get();
    let mut ui_settings: UiSettings = page.get();
    let before = control.clone();
    let ui_before = ui_settings.clone();

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Permission");
        widgets::caption(
            ui,
            look,
            "Looking at the screen never needs a yes. These switches decide what does.",
        );
        ui.add_space(look.theme.spacing.normal);
        let mut acts_freely = control.mode == ControlMode::Autonomous;
        widgets::setting_row(
            ui,
            look,
            "Act without asking",
            "Dendri clicks, types, drags and opens apps on its own. Off means it asks before each of those.",
            |ui| widgets::toggle(ui, look, &mut acts_freely),
        );
        control.mode = if acts_freely {
            ControlMode::Autonomous
        } else {
            ControlMode::Ask
        };
        widgets::setting_row(
            ui,
            look,
            "Ask before terminal commands",
            "Dendri shows the exact command and waits for your yes before running it, even while acting without asking.",
            |ui| widgets::toggle(ui, look, &mut control.ask_before_commands),
        );
        widgets::setting_row(
            ui,
            look,
            "Command time limit",
            "A command that runs longer is stopped, together with everything it started.",
            |ui| ui.add(Slider::new(&mut control.command_timeout_secs, 10..=900).suffix(" s")),
        );
        widgets::setting_row(
            ui,
            look,
            "Show Dendri in screenshots",
            "Off keeps Dendri out of every capture, yours and the ones it takes for itself.",
            |ui| widgets::toggle(ui, look, &mut control.include_own_ui_in_screenshots),
        );
        ui.add_space(look.theme.spacing.tight);
        if control.mode == ControlMode::Autonomous {
            widgets::status_dot(
                ui,
                color(look.theme.palette.driving),
                "Dendri acts without asking.",
            );
        }
        widgets::caption(
            ui,
            look,
            format!(
                "An orange banner shows while it drives. Press {} to stop it at any time. It will not type passwords or buy things unless you tell it to.",
                ui_settings.stop_keys()
            ),
        );
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Seeing and moving");
        ui.add_space(look.theme.spacing.normal);
        widgets::setting_row(
            ui,
            look,
            "Screenshot size",
            "Longest side sent to the model. Smaller is faster and cheaper.",
            |ui| {
                ui.add(
                    Slider::new(&mut control.screenshot_max_edge, 768..=2560)
                        .suffix(" px")
                        .step_by(32.0),
                )
            },
        );
        widgets::setting_row(ui, look, "Screenshot format", "", |ui| {
            widgets::segmented(
                ui,
                look,
                &mut control.image_format,
                &[(ImageFormat::Jpeg, "JPEG"), (ImageFormat::Png, "PNG")],
            )
        });
        if control.image_format == ImageFormat::Jpeg {
            widgets::setting_row(ui, look, "JPEG quality", "", |ui| {
                ui.add(Slider::new(&mut control.jpeg_quality, 40..=95))
            });
        }
        widgets::setting_row(
            ui,
            look,
            "Look after every action",
            "Dendri checks a fresh screenshot after each click or key press, like a person would.",
            |ui| widgets::toggle(ui, look, &mut control.look_after_action),
        );
        if control.look_after_action {
            widgets::setting_row(
                ui,
                look,
                "Wait before looking",
                "Gives windows and menus time to finish opening.",
                |ui| ui.add(Slider::new(&mut control.settle_ms, 0..=2000).suffix(" ms")),
            );
        }
        widgets::setting_row(
            ui,
            look,
            "Borrow your pointer when needed",
            "Dendri uses its own pointer. Games and some canvases only take real mouse input, and drags always do, so it borrows yours for a moment, says so, and puts it back.",
            |ui| widgets::toggle(ui, look, &mut control.borrow_real_pointer),
        );
        if control.borrow_real_pointer {
            widgets::setting_row(
                ui,
                look,
                "Glide while borrowing",
                "Moves smoothly so menus that open on hover still work.",
                |ui| widgets::toggle(ui, look, &mut control.glide_pointer),
            );
            widgets::setting_row(
                ui,
                look,
                "Take-over distance",
                "While Dendri borrows your pointer, moving it this far takes it back and stops the task.",
                |ui| ui.add(Slider::new(&mut control.take_back_distance, 4..=120).suffix(" px")),
            );
        }
        widgets::setting_row(
            ui,
            look,
            "Steps per task",
            "Dendri stops after this many actions.",
            |ui| ui.add(Slider::new(&mut control.max_steps, 5..=300)),
        );
        widgets::setting_row(
            ui,
            look,
            "Show where Dendri points",
            "Draws a small Dendri where it points, each click and the boxes it puts around things over your other apps. Your clicks pass through it.",
            |ui| widgets::toggle(ui, look, &mut ui_settings.show_pointer),
        );
        widgets::setting_row(
            ui,
            look,
            "Show what Dendri sees",
            "Adds the last picture Dendri took of the screen to the bubbles while it works.",
            |ui| widgets::toggle(ui, look, &mut ui_settings.show_glimpse),
        );
        if ui_settings.show_pointer {
            widgets::setting_row(
                ui,
                look,
                "Keep boxes on screen",
                "How long a box around something Dendri points out stays.",
                |ui| {
                    ui.add(
                        Slider::new(&mut ui_settings.highlight_secs, 2.0..=30.0)
                            .suffix(" s")
                            .step_by(1.0),
                    )
                },
            );
        }
    });

    if ui_settings != ui_before {
        page.update::<UiSettings>(|stored| *stored = ui_settings);
    }

    if control != before {
        let saved = control.clone();
        page.update::<ControlSettings>(|settings| *settings = saved);
        page.command(Command::ApplyControl);
    }
}
