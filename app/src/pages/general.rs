// Shortcuts, where the mascot sits, and extra instructions for the model.
use dendri_agent::AgentSettings;
use dendri_desktop::speech::Recognizer;
use dendri_desktop::startup;
use egui::{Slider, TextEdit, Ui};

use crate::hotkeys::HotkeyAction;
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::ui_settings::{DockSide, UiSettings, HANDS_FREE_PAUSE_RANGE, KEEP_LISTENING_RANGE};
use crate::widgets::{self, Tone};

/// Whether Dendri starts at sign-in, read from Windows once per visit to the page.
const STARTUP_SCRATCH: &str = "general.startup";
/// Why the last change to starting at sign-in did not work.
const STARTUP_PROBLEM_SCRATCH: &str = "general.startup.problem";

/// A shortcut's row in this page.
struct ShortcutField {
    title: &'static str,
    detail: &'static str,
}

/// In the same order as the three shortcuts in `UiSettings`.
const SHORTCUTS: [ShortcutField; 3] = [
    ShortcutField {
        title: "Open the prompt bar",
        detail: "",
    },
    ShortcutField {
        title: "Stop Dendri",
        detail: "Ends the current task, even while Dendri is clicking.",
    },
    ShortcutField {
        title: "Talk to Dendri",
        detail: "Hold it down and speak; let go to finish.",
    },
];
const SHORTCUT_SCRATCH: [&str; 3] = ["general.summon", "general.stop", "general.voice"];
/// Where the wake phrase is kept while it is typed, so the microphone is not reset on every key.
const WAKE_SCRATCH: &str = "general.wake";

/// Saves `combo` for `action`, clears what was typed for it, and asks for the shortcuts to be set up again.
fn use_shortcut(ui: &Ui, page: &mut PageContext<'_>, action: HotkeyAction, combo: &str) {
    let index = match action {
        HotkeyAction::Summon => 0,
        HotkeyAction::Stop => 1,
        HotkeyAction::Voice => 2,
    };
    set_scratch(ui, SHORTCUT_SCRATCH[index], combo.to_owned());
    let combo = combo.to_owned();
    page.update::<UiSettings>(move |settings| {
        let slot = match action {
            HotkeyAction::Summon => &mut settings.summon_hotkey,
            HotkeyAction::Stop => &mut settings.stop_hotkey,
            HotkeyAction::Voice => &mut settings.voice_hotkey,
        };
        *slot = combo;
    });
    page.command(Command::ApplyHotkeys);
}

/** Talking without a shortcut: off by default, and the caption says plainly that
the microphone stays open and where the words go. */
fn hands_free(ui: &mut Ui, page: &mut PageContext<'_>, ui_settings: &UiSettings) {
    let look = page.look;
    let mut on = ui_settings.hands_free;
    let detail = format!(
        "Say \"{}\" and then what you need. The microphone stays on while this is on, and Dendri shows a mic badge the whole time. What you say after the phrase goes to Windows' online speech recognition, just like holding the shortcut.",
        ui_settings.wake_phrase
    );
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

/// Earlier exchanges sent with a follow-up when the setting is on.
const FOLLOW_UP_TURNS: usize = 4;
/// Longest quiet spell, in minutes, that a conversation may span.
const FOLLOW_UP_MINUTES: std::ops::RangeInclusive<u64> = 1..=120;

/** Whether follow-ups carry the conversation so far, and for how long after
the last reply. */
fn follow_ups(ui: &mut Ui, page: &mut PageContext<'_>, agent: &AgentSettings) {
    let look = page.look;
    let mut on = agent.follow_up_turns > 0;
    widgets::setting_row(
        ui,
        look,
        "Remember the conversation",
        "Follow-ups like \"now save it\" include your last few requests and Dendri's answers.",
        |ui| widgets::toggle(ui, look, &mut on),
    );
    if on != (agent.follow_up_turns > 0) {
        let turns = if on { FOLLOW_UP_TURNS } else { 0 };
        page.update::<AgentSettings>(|settings| settings.follow_up_turns = turns);
    }
    if !on {
        return;
    }
    let mut minutes = agent.follow_up_minutes;
    widgets::setting_row(
        ui,
        look,
        "Start fresh after",
        "Minutes of quiet before the next request starts a new conversation.",
        |ui| ui.add(Slider::new(&mut minutes, FOLLOW_UP_MINUTES).suffix(" min")),
    );
    if minutes != agent.follow_up_minutes {
        page.update::<AgentSettings>(|settings| settings.follow_up_minutes = minutes);
    }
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

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Shortcuts");
        widgets::caption(
            ui,
            look,
            "These work from any app. Write them like Ctrl+Alt+Space.",
        );
        ui.add_space(look.theme.spacing.normal);
        let mut typed = [
            ui_settings.summon_hotkey.clone(),
            ui_settings.stop_hotkey.clone(),
            ui_settings.voice_hotkey.clone(),
        ];
        for (index, (field, shortcut)) in SHORTCUTS.iter().zip(typed.iter_mut()).enumerate() {
            let key = SHORTCUT_SCRATCH[index];
            let kept: String = scratch(ui, key);
            if !kept.is_empty() {
                *shortcut = kept;
            }
            widgets::setting_row(ui, look, field.title, field.detail, |ui| {
                widgets::text_field(
                    ui,
                    look,
                    TextEdit::singleline(shortcut).desired_width(180.0),
                )
            });
            set_scratch(ui, key, shortcut.clone());
        }
        let current = [
            &ui_settings.summon_hotkey,
            &ui_settings.stop_hotkey,
            &ui_settings.voice_hotkey,
        ];
        let changed = typed
            .iter()
            .zip(current)
            .any(|(typed, saved)| typed != saved);
        if changed {
            ui.add_space(look.theme.spacing.tight);
            if widgets::pill_button(ui, look, "Use these shortcuts", Some("check"), Tone::Dark)
                .clicked()
            {
                match typed
                    .iter()
                    .map(|text| crate::hotkeys::parse(text))
                    .find_map(Result::err)
                {
                    None => {
                        let [summon, stop, voice] = typed.map(|text| text.trim().to_owned());
                        page.update::<UiSettings>(|settings| {
                            settings.summon_hotkey = summon;
                            settings.stop_hotkey = stop;
                            settings.voice_hotkey = voice;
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
            "Works from any app while Dendri is busy. Each app still gets its Esc, and Dendri's own key presses never count.",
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
            "Dendri starts planning when you pause after a finished thought and hears the rest as you go. It only clicks or types once you stop talking.",
            |ui| widgets::toggle(ui, look, &mut early),
        );
        if early != ui_settings.act_while_talking {
            ui_settings.act_while_talking = early;
            page.update::<UiSettings>(|settings| settings.act_while_talking = early);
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
            let label = format!("Use {free} instead");
            if widgets::pill_button(ui, look, &label, Some("check"), Tone::Dark).clicked() {
                use_shortcut(ui, page, action, free);
            }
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
        follow_ups(ui, page, &agent);
    });

    start_at_sign_in(ui, page);

    ui.add_space(look.theme.spacing.loose);
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Quit Dendri", Some("close"), Tone::Raised).clicked() {
            page.command(Command::Quit);
        }
    });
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
answer, so it is read once per visit to the page, and the Store build, which
cannot start itself this way, shows nothing. */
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
