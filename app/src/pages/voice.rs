// Dendri's spoken voice: when it reads replies aloud, which voice, how fast and how loud.
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::speaker::VoiceInfo;
use egui::{RichText, Slider, Ui};

use crate::hearing_download::HearingState;
use crate::narrator::{SpeakReplies, SpeechSettings, RATE_RANGE};
use crate::page::{fold_card, scratch, set_scratch, Command, Page, PageContext};
use crate::voice_list::{self, Picked};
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
        let found = (page.voices)();
        set_scratch(ui, VOICES_SCRATCH, Some(found.clone()));
        found
    });

    fold_card(
        ui,
        page,
        "voice.dendri-s-voice",
        "Dendri's voice",
        "",
        true,
        |ui, page| {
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
            "Voice only speaks answers without a bubble, which still shows for code, tables and links. Text only keeps Dendri quiet.",
            |ui| {
                widgets::segmented(
                    ui,
                    look,
                    &mut when,
                    &[
                        (SpeakReplies::Always, "Voice and text"),
                        (SpeakReplies::VoiceOnly, "Voice only"),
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
        },
    );
    ui.add_space(look.theme.spacing.loose);
    hearing(ui, page);
}

/// The larger recognizer: download it, watch it arrive, or remove it.
fn hearing(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let Some((name, bytes)) = page.hearing.model() else {
        return;
    };
    let megabytes = bytes / 1_000_000;
    let state = page.hearing.state();
    let help = match &state {
        HearingState::Ready => tr!("{} is in use. It hears every language much better than the built-in recognizer, and takes a little longer to make out what you said.", name),
        HearingState::Failed(problem) => tr!("The download stopped: {}", problem),
        _ => tr!("Dendri understands every language with its built-in recognizer, best in English. {} hears the others much better. It's a {} MB download.", name, megabytes),
    };
    fold_card(
        ui,
        page,
        "voice.hearing",
        "Hearing",
        "",
        true,
        |ui, page| {
            ui.add_space(look.theme.spacing.normal);
            widgets::setting_row(ui, look, "Better hearing in every language", &help, |ui| {
                match state {
                    HearingState::Unavailable => {}
                    HearingState::Missing | HearingState::Failed(_) => {
                        if widgets::pill_button(ui, look, "Download", None, Tone::Dark).clicked() {
                            page.command(Command::DownloadHearing);
                        }
                    }
                    HearingState::Downloading { done, total } => {
                        let percent = done.saturating_mul(100) / total.max(1);
                        if widgets::pill_button(ui, look, "Cancel", None, Tone::Raised).clicked() {
                            page.command(Command::CancelHearing);
                        }
                        ui.label(format!("{percent}%"));
                        // The progress only moves while the page is drawn again.
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(250));
                    }
                    HearingState::Ready => {
                        if widgets::pill_button(ui, look, "Remove", None, Tone::Raised).clicked() {
                            page.command(Command::RemoveHearing);
                        }
                    }
                }
            });
        },
    );
}

/** The voices, each on a tile. The empty id means Dendri's own default, so
that one counts as chosen until the user picks another. */
fn voice_choice(
    ui: &mut Ui,
    page: &mut PageContext<'_>,
    speech: &SpeechSettings,
    installed: &[VoiceInfo],
) {
    let look = page.look;
    let Some(first) = installed.first() else {
        widgets::setting_row(
            ui,
            look,
            "Voice",
            "No voices were found. Windows adds them with a language in Settings > Time & language > Speech.",
            |ui| ui.label(t(SYSTEM_VOICE)),
        );
        return;
    };
    let known = installed.iter().any(|voice| voice.id == speech.voice);
    let chosen = if known { &speech.voice } else { &first.id };
    let name = installed
        .iter()
        .find(|voice| voice.id == *chosen)
        .map_or("", |voice| voice.name.as_str());
    let help = if first.built_in() {
        "Pick who Dendri sounds like. Its own voices are built in and work offline; the play button lets you hear one first."
    } else {
        "Voices that come with Windows. More can be added in Windows' speech settings."
    };
    widgets::setting_row(ui, look, "Voice", help, |ui| {
        ui.label(RichText::new(name).color(look.ink()).strong());
    });
    match voice_list::show(ui, look, installed, chosen) {
        Some(Picked::Chosen(id)) => {
            // The default is kept as the empty id, which also stands for a voice that is gone.
            let voice = if id == first.id { String::new() } else { id };
            page.update::<SpeechSettings>(|settings| settings.voice = voice);
            page.command(Command::SpeakSample);
        }
        Some(Picked::Heard(id)) => page.command(Command::HearVoice(id)),
        None => {}
    }
    ui.add_space(look.theme.spacing.normal);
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
    let volume = volume / 100.0;
    let changed =
        (rate - speech.rate).abs() > f32::EPSILON || (volume - speech.volume).abs() > f32::EPSILON;
    if changed {
        page.update::<SpeechSettings>(|settings| {
            settings.rate = rate;
            settings.volume = volume;
        });
    }
}
