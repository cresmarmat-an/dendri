// Dendri's spoken voice: when it reads replies aloud, which voice, how fast and how loud.
use dendri_desktop::speaker::{voices, VoiceInfo};
use egui::{ComboBox, Slider, Ui};

use crate::narrator::{SpeakReplies, SpeechSettings, LIMIT_RANGE, RATE_RANGE};
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};

/// The installed voices, listed once per visit to the page because listing them is slow.
const VOICES_SCRATCH: &str = "voice.installed";
/// Shown for the empty voice id when only Windows' voices are installed.
const SYSTEM_VOICE: &str = "Windows default";

pub fn register() -> Page {
    Page {
        id: "voice",
        title: "Voice",
        icon: "mic",
        order: 15,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let speech: SpeechSettings = page.get();
    let installed: Option<Vec<VoiceInfo>> = scratch(ui, VOICES_SCRATCH);
    let installed = installed.unwrap_or_else(|| {
        let found = voices();
        set_scratch(ui, VOICES_SCRATCH, Some(found.clone()));
        found
    });

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Dendri's voice");
        widgets::caption(
            ui,
            look,
            "Dendri reads aloud everything it says as it comes in: answers, the questions it asks before acting and what went wrong. Code, tables and links stay on screen. Talk to it, press Esc twice or send something new to cut it off.",
        );
        ui.add_space(look.theme.spacing.normal);

        let mut when = speech.speak_replies;
        widgets::setting_row(
            ui,
            look,
            "Dendri replies with",
            "Text only keeps Dendri quiet and shows everything in its bubbles.",
            |ui| {
                widgets::segmented(
                    ui,
                    look,
                    &mut when,
                    &[
                        (SpeakReplies::Always, "Voice and text"),
                        (SpeakReplies::Never, "Text only"),
                    ],
                )
            },
        );
        if when != speech.speak_replies {
            page.update::<SpeechSettings>(|settings| settings.speak_replies = when);
        }
        if speech.speak_replies == SpeakReplies::Never {
            return;
        }
        voice_choice(ui, page, &speech, &installed);
        delivery(ui, page, &speech);
        ui.add_space(look.theme.spacing.tight);
        if widgets::pill_button(ui, look, "Hear a sample", Some("mic"), Tone::Dark).clicked() {
            page.command(Command::SpeakSample);
        }
    });
}

fn voice_choice(
    ui: &mut Ui,
    page: &mut PageContext<'_>,
    speech: &SpeechSettings,
    installed: &[VoiceInfo],
) {
    let look = page.look;
    if installed.is_empty() {
        widgets::setting_row(
            ui,
            look,
            "Voice",
            "No voices were found. Windows adds them with a language in Settings > Time & language > Speech.",
            |ui| ui.label(SYSTEM_VOICE),
        );
        return;
    }
    let mut chosen = speech.voice.clone();
    // The empty id is Dendri's own voice when it is installed, so it is not listed twice.
    let own = installed.iter().find(|voice| voice.built_in());
    let default_name = own.map_or(SYSTEM_VOICE.to_owned(), |voice| voice.name.clone());
    let others: Vec<&VoiceInfo> = installed
        .iter()
        .filter(|voice| Some(*voice) != own)
        .collect();
    let shown = others
        .iter()
        .find(|voice| voice.id == chosen)
        .map_or(default_name.clone(), |voice| label(voice));
    let help = if own.is_some() {
        "Dendri's own voice works offline. Voices that come with Windows are here too."
    } else {
        "Voices that come with Windows. More can be added in Windows' speech settings."
    };
    widgets::setting_row(ui, look, "Voice", help, |ui| {
        ComboBox::from_id_salt("voice.choice")
            .selected_text(shown)
            .width(220.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, String::new(), default_name.as_str());
                for voice in &others {
                    ui.selectable_value(&mut chosen, voice.id.clone(), label(voice));
                }
            })
    });
    if chosen != speech.voice {
        page.update::<SpeechSettings>(move |settings| settings.voice = chosen);
        page.command(Command::SpeakSample);
    }
}

fn label(voice: &VoiceInfo) -> String {
    format!("{} ({})", voice.name, voice.language)
}

fn delivery(ui: &mut Ui, page: &mut PageContext<'_>, speech: &SpeechSettings) {
    let look = page.look;
    let mut rate = speech.rate;
    widgets::setting_row(ui, look, "Speed", "1.0 is normal.", |ui| {
        ui.add(Slider::new(&mut rate, RATE_RANGE).step_by(0.05).suffix("x"))
    });
    let mut volume = speech.volume * 100.0;
    widgets::setting_row(ui, look, "Volume", "", |ui| {
        ui.add(
            Slider::new(&mut volume, 0.0..=100.0)
                .step_by(5.0)
                .suffix("%"),
        )
    });
    let mut limit = speech.spoken_limit_chars;
    widgets::setting_row(
        ui,
        look,
        "Longest reply read out",
        "In characters. Past this Dendri says the rest is on screen.",
        |ui| ui.add(Slider::new(&mut limit, LIMIT_RANGE).step_by(20.0)),
    );
    let volume = volume / 100.0;
    let changed = (rate - speech.rate).abs() > f32::EPSILON
        || (volume - speech.volume).abs() > f32::EPSILON
        || limit != speech.spoken_limit_chars;
    if changed {
        page.update::<SpeechSettings>(|settings| {
            settings.rate = rate;
            settings.volume = volume;
            settings.spoken_limit_chars = limit;
        });
    }
}
