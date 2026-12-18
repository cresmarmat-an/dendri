// Whether Dendri asks before acting, and how it sees and drives the screen.
use dendri_agent::{ControlMode, ControlSettings};
use dendri_desktop::ImageFormat;
use egui::{RichText, Slider, Ui};

use crate::look::color;
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::ui_settings::UiSettings;
use crate::widgets::{self, Tone};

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
            "Looking at the screen never needs a yes. Clicking, typing and dragging do, unless you turn that off here.",
        );
        ui.add_space(look.theme.spacing.normal);
        let mut wanted = control.mode;
        widgets::segmented(
            ui,
            look,
            &mut wanted,
            &[
                (ControlMode::Ask, "Ask me first"),
                (ControlMode::Autonomous, "Act without asking"),
            ],
        );
        let mut confirming: bool = scratch(ui, "control.confirm");
        if wanted == ControlMode::Autonomous && control.mode == ControlMode::Ask {
            confirming = true;
        }
        if wanted == ControlMode::Ask {
            control.mode = ControlMode::Ask;
            confirming = false;
        }
        if confirming {
            ui.add_space(look.theme.spacing.normal);
            let warning = color(look.theme.palette.driving);
            ui.label(
                RichText::new("Dendri will click, type and drag on its own.")
                    .strong()
                    .color(warning),
            );
            widgets::caption(
                ui,
                look,
                format!(
                    "An orange banner shows while it drives. Move your mouse to take over, or press {} to stop it. It still will not type passwords or buy things unless you tell it to.",
                    ui_settings.stop_keys()
                ),
            );
            ui.horizontal(|ui| {
                if widgets::pill_button(ui, look, "Turn it on", Some("cursor"), Tone::Danger)
                    .clicked()
                {
                    control.mode = ControlMode::Autonomous;
                    confirming = false;
                }
                if widgets::pill_button(ui, look, "Keep asking", None, Tone::Raised).clicked() {
                    confirming = false;
                }
            });
        }
        set_scratch(ui, "control.confirm", confirming);
        if control.mode == ControlMode::Autonomous {
            ui.add_space(look.theme.spacing.tight);
            widgets::status_dot(
                ui,
                color(look.theme.palette.driving),
                "Dendri acts without asking.",
            );
        }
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
            "Glide the pointer",
            "Moves smoothly so menus that open on hover still work.",
            |ui| widgets::toggle(ui, look, &mut control.glide_pointer),
        );
        widgets::setting_row(
            ui,
            look,
            "Take-over distance",
            "How far you move the mouse before Dendri stops.",
            |ui| ui.add(Slider::new(&mut control.take_back_distance, 4..=120).suffix(" px")),
        );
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
            "Draws its pointer, each click and the boxes it puts around things over your other apps. Clicks pass through, and screenshots leave it out.",
            |ui| widgets::toggle(ui, look, &mut ui_settings.show_pointer),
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
