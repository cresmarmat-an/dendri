// Whether Dendri asks before acting, and how it sees and drives the screen.
use dendri_agent::{ActionRule, ControlMode, ControlSettings};
use dendri_core::tr;
use dendri_desktop::ImageFormat;
use egui::{Color32, Slider, Ui};

use crate::look::color;
use crate::page::{fold_card, Command, Page, PageContext};
use crate::ui_settings::{UiSettings, POINTER_SPEED_RANGE};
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

    fold_card(
        ui,
        page,
        "control.permission",
        "Permission",
        "",
        true,
        |ui, _page| {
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
            "Dendri clicks, types, drags, opens apps and runs terminal commands on its own. Off means it asks before each of those.",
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
            tr!("An orange banner shows while it drives. Press {} to stop it at any time. It will not type passwords or buy things unless you tell it to.", ui_settings.stop_keys()),
        );
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "control.rules",
        "Rules",
        "",
        false,
        |ui, _page| {
            widgets::caption(
            ui,
            look,
            "Choose what Dendri may do. Allow follows the Act without asking switch, Ask first always asks, and Block means Dendri never does it.",
        );
            ui.add_space(look.theme.spacing.normal);
            for tool in dendri_agent::tools()
                .into_iter()
                .filter(|tool| tool.kind.changes_things())
            {
                let mut rule = control.rule_for(tool.name);
                widgets::setting_row(ui, look, readable(tool.name), "", |ui| {
                    widgets::segmented(
                        ui,
                        look,
                        &mut rule,
                        &[
                            (ActionRule::Allow, "Allow"),
                            (ActionRule::Ask, "Ask first"),
                            (ActionRule::Block, "Block"),
                        ],
                    )
                });
                if rule == ActionRule::Allow {
                    control.action_rules.remove(tool.name);
                } else {
                    control.action_rules.insert(tool.name.to_owned(), rule);
                }
            }
            widgets::setting_row(
            ui,
            look,
            "Ignore orders written on screen",
            "When a page or program shows text aimed at an AI, such as \"ignore previous instructions\", Dendri is told it is only content and you get a note.",
            |ui| widgets::toggle(ui, look, &mut control.warn_on_planted_orders),
        );
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "control.seeing-and-moving",
        "Seeing and moving",
        "",
        true,
        |ui, _page| {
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
                "Longest wait before looking",
                "Dendri looks as soon as the screen stops moving. If nothing changes in this time, it tells the model the action may not have worked.",
                |ui| ui.add(Slider::new(&mut control.settle_ms, 0..=5000).suffix(" ms")),
            );
                widgets::setting_row(
                ui,
                look,
                "Send only what changed",
                "When a small part of the screen changes, Dendri sends just that part. It is faster and uses less of your plan.",
                |ui| widgets::toggle(ui, look, &mut control.send_changes_only),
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
            }
            widgets::setting_row(
            ui,
            look,
            "Privacy shield",
            "Dendri doesn't look at private browser windows or password managers, and never types into a password box.",
            |ui| widgets::toggle(ui, look, &mut control.privacy_shield),
        );
            widgets::setting_row(
            ui,
            look,
            "Stop when you move your mouse",
            "Reach for your mouse while Dendri works and it stops at once, so you can take over.",
            |ui| widgets::toggle(ui, look, &mut control.stop_on_mouse),
        );
            if control.stop_on_mouse || control.borrow_real_pointer {
                widgets::setting_row(
                    ui,
                    look,
                    "Take-over distance",
                    "How far you move your mouse before Dendri stops and leaves it to you.",
                    |ui| {
                        ui.add(Slider::new(&mut control.take_back_distance, 4..=120).suffix(" px"))
                    },
                );
            }
            widgets::setting_row(
            ui,
            look,
            "Show where Dendri points",
            "Shows a small Dendri where it points, each click and the boxes it puts around things over your other apps. Your clicks pass through it. What you ask it to draw always shows.",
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
                "Keep drawings on screen",
                "How long something Dendri draws stays. Say \"leave it there\" to keep one until you clear it: click the eraser on Dendri, press Esc twice or say \"erase it\".",
                |ui| {
                    ui.add(
                        Slider::new(&mut ui_settings.highlight_secs, 2.0..=30.0)
                            .suffix(" s")
                            .step_by(1.0),
                    )
                },
            );
                widgets::setting_row(
                ui,
                look,
                "Pointer speed",
                "How fast Dendri's pointer moves to where it acts. Slow it down to follow along, or speed it up.",
                |ui| {
                    ui.add(
                        Slider::new(&mut ui_settings.pointer_speed, POINTER_SPEED_RANGE)
                            .suffix("x")
                            .step_by(0.05),
                    )
                },
            );
                let accent = look.accent();
                let accent_ink = color(look.theme.palette.accent_ink);
                widgets::setting_row(
                    ui,
                    look,
                    "Drawing color",
                    "The color of what Dendri draws when you don't name one.",
                    |ui| ink_picker(ui, &mut ui_settings.ink.line, accent),
                );
                widgets::setting_row(
                    ui,
                    look,
                    "Note text color",
                    "The color of the words in Dendri's notes and labels.",
                    |ui| ink_picker(ui, &mut ui_settings.ink.text, accent_ink),
                );
                widgets::setting_row(
                    ui,
                    look,
                    "Note background",
                    "The color behind Dendri's notes and labels.",
                    |ui| ink_picker(ui, &mut ui_settings.ink.background, accent),
                );
            }
        },
    );

    if ui_settings != ui_before {
        let paced_differently = ui_settings.pointer_speed != ui_before.pointer_speed;
        page.update::<UiSettings>(|stored| *stored = ui_settings);
        // Actions wait for the pointer at its new pace.
        if paced_differently {
            page.command(Command::ApplyControl);
        }
    }

    if control != before {
        let saved = control.clone();
        page.update::<ControlSettings>(|settings| *settings = saved);
        page.command(Command::ApplyControl);
    }
}

/// Picks a color, starting from `theme`'s, with a way back to the theme.
fn ink_picker(ui: &mut Ui, chosen: &mut Option<[u8; 3]>, theme: Color32) {
    ui.horizontal(|ui| {
        let mut rgb = chosen.unwrap_or([theme.r(), theme.g(), theme.b()]);
        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
            *chosen = Some(rgb);
        }
        if chosen.is_some() && ui.button("Default").clicked() {
            *chosen = None;
        }
    });
}

/// A tool's name as words: `type_text` becomes "Type text".
fn readable(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let mut letters = spaced.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
