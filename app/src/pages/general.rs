// Shortcuts, where the mascot sits, and extra instructions for the model.
use dendri_agent::AgentSettings;
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::speech::Recognizer;
use dendri_desktop::startup;
use egui::{Slider, TextEdit, Ui};

use crate::alerts::AlertSettings;
use crate::hotkeys::HotkeyAction;
use crate::page::{fold_card, scratch, set_scratch, Command, Page, PageContext};
use crate::ui_settings::{DockSide, UiSettings, HANDS_FREE_PAUSE_RANGE, KEEP_LISTENING_RANGE};
use crate::widgets::{self, Tone};

/// Whether Dendri starts at sign-in, read from Windows once per visit to the page.
const STARTUP_SCRATCH: &str = "general.startup";
/// Why the last change to starting at sign-in did not work.
const STARTUP_PROBLEM_SCRATCH: &str = "general.startup.problem";

/// Where a shortcut is kept while it is typed.
fn shortcut_scratch(action: HotkeyAction) -> String {
    format!("general.shortcut.{action:?}")
}

/// Where the wake phrase is kept while it is typed, so the microphone is not reset on every key.
const WAKE_SCRATCH: &str = "general.wake";

/// Saves `combo` for `action`, clears what was typed for it, and asks for the shortcuts to be set up again.
fn use_shortcut(ui: &Ui, page: &mut PageContext<'_>, action: HotkeyAction, combo: &str) {
    set_scratch(ui, &shortcut_scratch(action), combo.to_owned());
    let combo = combo.to_owned();
    page.update::<UiSettings>(move |settings| action.set_combo(settings, combo));
    page.command(Command::ApplyHotkeys);
}

/** Talking without a shortcut: off by default, and the caption says plainly that
the microphone stays open and where the words go. */
fn hands_free(ui: &mut Ui, page: &mut PageContext<'_>, ui_settings: &UiSettings) {
    let look = page.look;
    let mut on = ui_settings.hands_free;
    let heard_by = t(match ui_settings.voice_recognizer {
        Recognizer::Dendri => {
            "What you say is made out on this computer by Dendri's own recognizer."
        }
        Recognizer::Windows => {
            "What you say after the phrase goes to Windows' online speech recognition."
        }
    });
    let detail = tr!("Say \"{}\" and then what you need. The microphone stays on while this is on, and Dendri shows a mic badge the whole time. {}", ui_settings.wake_phrase, heard_by);
    widgets::setting_row(ui, look, "Talk without a shortcut", &detail, |ui| {
        widgets::toggle(ui, look, &mut on)
    });
    if on != ui_settings.hands_free {
        page.update::<UiSettings>(|settings| settings.hands_free = on);
    }
    if !ui_settings.hands_free {
        return;
    }

    let mut phrase: String = scratch(ui, WAKE_SCRATCH);
    if phrase.is_empty() {
        phrase.clone_from(&ui_settings.wake_phrase);
    }
    let field = widgets::setting_row(
        ui,
        look,
        "Wake phrase",
        "Two or three words you would not say by accident work best.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut phrase).desired_width(180.0),
            )
        },
    );
    let typed = phrase.trim().to_owned();
    if field.lost_focus() && !typed.is_empty() && typed != ui_settings.wake_phrase {
        page.update::<UiSettings>(move |settings| settings.wake_phrase = typed);
    }
    set_scratch(ui, WAKE_SCRATCH, phrase);

    let mut pause = ui_settings.hands_free_pause_secs;
    widgets::setting_row(
        ui,
        look,
        "Pause that ends it",
        "How long you stay quiet before Dendri takes what you said.",
        |ui| {
            ui.add(
                Slider::new(&mut pause, HANDS_FREE_PAUSE_RANGE)
                    .suffix(" s")
                    .step_by(0.5),
            )
        },
    );
    if pause != ui_settings.hands_free_pause_secs {
        page.update::<UiSettings>(|settings| settings.hands_free_pause_secs = pause);
    }
}

/// Scratch key for the Start fresh confirmation.
const CONFIRM_FRESH: &str = "general-confirm-start-fresh";

/** Whether requests carry the running conversation, how much of it Dendri
holds, and Start fresh, which forgets it after one confirmation. */
fn conversation(ui: &mut Ui, page: &mut PageContext<'_>, agent: &AgentSettings) {
    let look = page.look;
    let mut on = agent.remember_conversation;
    widgets::setting_row(
        ui,
        look,
        "Remember the conversation",
        "One conversation that lasts across restarts, so follow-ups like \"now save it\" make sense. It is kept on this computer. Recent exchanges go to your AI with each request whole, and older ones in brief.",
        |ui| widgets::toggle(ui, look, &mut on),
    );
    if on != agent.remember_conversation {
        page.update::<AgentSettings>(|settings| settings.remember_conversation = on);
    }
    let exchanges = page.history.exchanges();
    if agent.remember_conversation && !on && exchanges > 0 {
        // Off keeps no more of it; whether the rest goes too is the user's to say.
        set_scratch(ui, CONFIRM_FRESH, true);
    }
    let held = match exchanges {
        0 => t("Nothing yet.").to_owned(),
        1 => t("Dendri holds 1 exchange.").to_owned(),
        many => tr!("Dendri holds {} exchanges.", many),
    };
    let confirming: bool = scratch(ui, CONFIRM_FRESH);
    widgets::setting_row(
        ui,
        look,
        "Start fresh",
        tr!(
            "Forgets the whole conversation, here and on disk. Memory notes and the history stay. {}",
            held
        ),
        |ui| {
            let enabled = exchanges > 0 && !confirming;
            ui.add_enabled_ui(enabled, |ui| {
                if widgets::pill_button(ui, look, "Start fresh", Some("refresh"), Tone::Raised)
                    .clicked()
                {
                    set_scratch(ui, CONFIRM_FRESH, true);
                }
            });
        },
    );
    if !confirming {
        return;
    }
    widgets::caption(
        ui,
        look,
        "This deletes the whole conversation. It cannot be undone.",
    );
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Start fresh", Some("trash"), Tone::Danger).clicked() {
            set_scratch(ui, CONFIRM_FRESH, false);
            if let Err(error) = page.history.clear() {
                tracing::warn!(%error, "could not delete the conversation");
                *page.notice = Some(tr!("The conversation could not be deleted: {}", error));
            }
        }
        if widgets::pill_button(ui, look, "Keep it", Some("close"), Tone::Ghost).clicked() {
            set_scratch(ui, CONFIRM_FRESH, false);
        }
    });
}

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

    fold_card(
        ui,
        page,
        "general.shortcuts",
        "Shortcuts",
        "",
        true,
        |ui, page| {
            widgets::caption(
                ui,
                look,
                "These work from any app. Write them like Ctrl+Alt+Space.",
            );
            ui.add_space(look.theme.spacing.normal);
            let mut typed = HotkeyAction::ALL.map(|action| action.combo(&ui_settings).to_owned());
            for (action, shortcut) in HotkeyAction::ALL.into_iter().zip(typed.iter_mut()) {
                let key = shortcut_scratch(action);
                let kept: String = scratch(ui, &key);
                if !kept.is_empty() {
                    *shortcut = kept;
                }
                let (title, detail) = action.row();
                widgets::setting_row(ui, look, title, detail, |ui| {
                    widgets::text_field(
                        ui,
                        look,
                        TextEdit::singleline(shortcut).desired_width(180.0),
                    )
                });
                set_scratch(ui, &key, shortcut.clone());
            }
            let changed = HotkeyAction::ALL
                .iter()
                .zip(&typed)
                .any(|(action, typed)| action.combo(&ui_settings) != typed);
            if changed {
                ui.add_space(look.theme.spacing.tight);
                if widgets::pill_button(ui, look, "Use these shortcuts", Some("tick"), Tone::Dark)
                    .clicked()
                {
                    match typed
                        .iter()
                        .map(|text| crate::hotkeys::parse(text))
                        .find_map(Result::err)
                    {
                        None => {
                            page.update::<UiSettings>(|settings| {
                                for (action, combo) in HotkeyAction::ALL.into_iter().zip(&typed) {
                                    action.set_combo(settings, combo.trim().to_owned());
                                }
                            });
                            page.command(Command::ApplyHotkeys);
                        }
                        Some(problem) => *page.notice = Some(problem),
                    }
                }
            }
            let mut escape_twice = ui_settings.escape_twice_stops;
            widgets::setting_row(
            ui,
            look,
            "Press Esc twice to stop",
            "Works from any app while Dendri is busy, and clears what it drew. Each app still gets its Esc, and Dendri's own key presses never count.",
            |ui| widgets::toggle(ui, look, &mut escape_twice),
        );
            if escape_twice != ui_settings.escape_twice_stops {
                ui_settings.escape_twice_stops = escape_twice;
                page.update::<UiSettings>(|settings| settings.escape_twice_stops = escape_twice);
            }
            let mut recognizer = ui_settings.voice_recognizer;
            widgets::setting_row(
            ui,
            look,
            "Understand speech with",
            "Dendri's own works offline with English and Filipino. Windows uses its online speech recognition.",
            |ui| {
                widgets::segmented(
                    ui,
                    look,
                    &mut recognizer,
                    &[(Recognizer::Dendri, "Dendri"), (Recognizer::Windows, "Windows")],
                )
            },
        );
            if recognizer != ui_settings.voice_recognizer {
                ui_settings.voice_recognizer = recognizer;
                page.update::<UiSettings>(|settings| settings.voice_recognizer = recognizer);
            }
            let mut sends = ui_settings.voice_sends;
            widgets::setting_row(
                ui,
                look,
                "Send when I stop talking",
                "Off leaves what you said in the box to check first.",
                |ui| widgets::toggle(ui, look, &mut sends),
            );
            if sends != ui_settings.voice_sends {
                ui_settings.voice_sends = sends;
                page.update::<UiSettings>(|settings| settings.voice_sends = sends);
            }
            let mut early = ui_settings.act_while_talking;
            widgets::setting_row(
            ui,
            look,
            "Start while I'm talking",
            "Dendri starts when you pause after a finished thought and hears the rest as you go.",
            |ui| widgets::toggle(ui, look, &mut early),
        );
            if early != ui_settings.act_while_talking {
                ui_settings.act_while_talking = early;
                page.update::<UiSettings>(|settings| settings.act_while_talking = early);
            }
            if ui_settings.act_while_talking {
                let mut eager = ui_settings.act_before_quiet;
                widgets::setting_row(
                ui,
                look,
                "Click and type while I'm talking",
                "Dendri acts as soon as it knows what to do. Turn this off to have it wait until you stop talking before it clicks or types.",
                |ui| widgets::toggle(ui, look, &mut eager),
            );
                if eager != ui_settings.act_before_quiet {
                    ui_settings.act_before_quiet = eager;
                    page.update::<UiSettings>(|settings| settings.act_before_quiet = eager);
                }
            }
            keep_listening(ui, page, &ui_settings);
            hands_free(ui, page, &ui_settings);
            for problem in page.hotkey_problems {
                ui.add_space(look.theme.spacing.tight);
                ui.colored_label(
                    crate::look::color(look.theme.palette.danger),
                    &problem.message,
                );
                let (Some(action), Some(free)) = (problem.action, problem.free_instead.as_deref())
                else {
                    continue;
                };
                let label = tr!("Use {} instead", free);
                if widgets::pill_button(ui, look, &label, Some("tick"), Tone::Dark).clicked() {
                    use_shortcut(ui, page, action, free);
                }
            }
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "general.mascot",
        "Mascot",
        "",
        true,
        |ui, page| {
            ui.add_space(look.theme.spacing.normal);
            let mut side = ui_settings.dock_side;
            widgets::setting_row(
                ui,
                look,
                "Screen edge",
                "You can also drag Dendri to either side.",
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
                "Seconds without use. 0 keeps Dendri fully out.",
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
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "general.your-instructions",
        "Your instructions",
        "",
        true,
        |ui, page| {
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
            conversation(ui, page, &agent);
        },
    );

    notifications(ui, page);
    start_at_sign_in(ui, page);
}

/// Which of Dendri's news Windows shows in the corner of the screen.
fn notifications(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut alerts: AlertSettings = page.get();
    let before = alerts.clone();
    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "general.notifications",
        "Notifications",
        "",
        true,
        |ui, _page| {
            widgets::setting_row(
                ui,
                look,
                "When a long task ends",
                tr!(
                    "For tasks that took {} seconds or more, while you are in another app.",
                    alerts.long_task_secs
                ),
                |ui| widgets::toggle(ui, look, &mut alerts.finished),
            );
            widgets::setting_row(
                ui,
                look,
                "When Dendri needs your yes",
                "Reminders and scheduled tasks always show.",
                |ui| widgets::toggle(ui, look, &mut alerts.asks),
            );
        },
    );
    if alerts != before {
        page.update::<AlertSettings>(|stored| *stored = alerts);
    }
}

/** Whether a spoken conversation goes on without the key, and how long Dendri
waits for the next words. It needs Dendri's own recognizer, which works offline. */
fn keep_listening(ui: &mut Ui, page: &mut PageContext<'_>, ui_settings: &UiSettings) {
    let look = page.look;
    let mut on = ui_settings.keep_listening;
    widgets::setting_row(
        ui,
        look,
        "Keep talking without the shortcut",
        "After you say something, Dendri listens while it works, so \"stop\", \"instead, ...\" or a yes or no to its question work by voice, then waits a few seconds for your next words once it has answered. Only with Dendri's own recognizer, which stays on your computer.",
        |ui| widgets::toggle(ui, look, &mut on),
    );
    if on != ui_settings.keep_listening {
        page.update::<UiSettings>(|settings| settings.keep_listening = on);
    }
    if !on {
        return;
    }
    let mut wait = ui_settings.keep_listening_secs;
    widgets::setting_row(
        ui,
        look,
        "Wait for my next words",
        "How long Dendri listens after it answers before the microphone closes.",
        |ui| {
            ui.add(
                Slider::new(&mut wait, KEEP_LISTENING_RANGE)
                    .suffix(" s")
                    .step_by(1.0),
            )
        },
    );
    if (wait - ui_settings.keep_listening_secs).abs() > f32::EPSILON {
        page.update::<UiSettings>(|settings| settings.keep_listening_secs = wait);
    }
}

/** Whether Dendri starts when the user signs in to Windows. Windows keeps the
answer, so it is read once per visit to the page. */
fn start_at_sign_in(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    if !startup::available() {
        return;
    }
    let known: Option<bool> = scratch(ui, STARTUP_SCRATCH);
    let mut on = known.unwrap_or_else(|| {
        let found = startup::enabled();
        set_scratch(ui, STARTUP_SCRATCH, Some(found));
        found
    });
    let before = on;
    ui.add_space(look.theme.spacing.normal);
    widgets::card(ui, look, |ui| {
        widgets::setting_row(
            ui,
            look,
            "Start Dendri when I sign in",
            "Windows opens Dendri for you after you sign in. You can also turn this off in Windows Settings > Apps > Startup.",
            |ui| widgets::toggle(ui, look, &mut on),
        );
        let problem: Option<String> = scratch(ui, STARTUP_PROBLEM_SCRATCH);
        if let Some(problem) = problem {
            ui.colored_label(crate::look::color(look.theme.palette.danger), problem);
        }
    });
    if on == before {
        return;
    }
    match startup::set_enabled(on) {
        Ok(()) => {
            set_scratch(ui, STARTUP_SCRATCH, Some(on));
            set_scratch::<Option<String>>(ui, STARTUP_PROBLEM_SCRATCH, None);
        }
        Err(problem) => {
            tracing::warn!(%problem, "could not change starting at sign-in");
            set_scratch(ui, STARTUP_PROBLEM_SCRATCH, Some(problem));
        }
    }
}
