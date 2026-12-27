// What Dendri finds on this computer: model programs, local servers, keys, microphone, voice files and screen.
use dendri_core::{i18n::t, tr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dendri_agent::ProviderStatus;
use dendri_desktop::mic::MicMeter;
use egui::{Color32, Id, Ui};

use crate::hearing_download::HearingState;
use crate::look::{color, Look};
use crate::page::{fold_card, Command, Page, PageContext};
use crate::state::ModelCatalog;
use crate::widgets::{self, Tone};

/// How long a check that asks the system stays fresh, so the page does not ask every frame.
const FRESH_FOR: Duration = Duration::from_secs(3);
/// How long the microphone test listens before it lets the microphone go.
const MIC_TEST: Duration = Duration::from_secs(6);
/// Level above which the microphone test counts as having heard something.
const HEARD_LEVEL: f32 = 0.02;

pub fn register() -> Page {
    Page {
        id: "diagnostics",
        title: "Diagnostics",
        icon: "pulse",
        order: 85,
        show,
    }
}

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Good,
    Attention,
    Bad,
    Checking,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Check {
    group: &'static str,
    name: String,
    verdict: Verdict,
    detail: String,
}

/// The microphone test while it listens, kept between frames.
#[derive(Clone)]
struct MicTest {
    meter: Arc<MicMeter>,
    started: Instant,
    loudest: f32,
}

fn mic_id() -> Id {
    Id::unique("diagnostics-mic-test")
}

fn result_id() -> Id {
    Id::unique("diagnostics-mic-result")
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut checks = model_checks(page.catalog);
    checks.extend(voice_checks(ui, page));
    checks.extend(cached(ui, "diagnostics-screen", screen_checks));
    if let Some(error) = page.bridge_error {
        checks.push(Check {
            group: "Tools",
            name: t("Tools for Claude Code, Codex and Antigravity").into(),
            verdict: Verdict::Bad,
            detail: error.to_owned(),
        });
    } else {
        checks.push(Check {
            group: "Tools",
            name: t("Tools for Claude Code, Codex and Antigravity").into(),
            verdict: Verdict::Good,
            detail: t("Ready").into(),
        });
    }
    let mic = mic_check(ui);

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "What Dendri finds on this computer");
        widgets::caption(
            ui,
            look,
            "Everything here is checked on this computer; nothing is sent anywhere.",
        );
        ui.add_space(look.theme.spacing.normal);
        ui.horizontal(|ui| {
            if widgets::pill_button(ui, look, "Check again", Some("refresh"), Tone::Raised)
                .clicked()
            {
                page.command(Command::RefreshModels);
            }
            if widgets::pill_button(ui, look, "Copy report", Some("copy"), Tone::Raised).clicked() {
                let mut all = checks.clone();
                all.push(mic.clone());
                ui.ctx().copy_text(report(&all));
                *page.notice = Some(t("Copied. Paste it wherever you need help.").into());
            }
        });
    });

    let mut groups: Vec<&'static str> = Vec::new();
    for check in &checks {
        if !groups.contains(&check.group) {
            groups.push(check.group);
        }
    }
    for group in groups {
        ui.add_space(look.theme.spacing.loose);
        widgets::card(ui, look, |ui| {
            widgets::heading(ui, look, group);
            ui.add_space(look.theme.spacing.tight);
            for check in checks.iter().filter(|check| check.group == group) {
                line(ui, look, check);
            }
        });
    }

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "diagnostics.microphone",
        "Microphone",
        "",
        true,
        |ui, _page| {
            ui.add_space(look.theme.spacing.tight);
            line(ui, look, &mic);
            ui.add_space(look.theme.spacing.tight);
            let testing = ui
                .ctx()
                .data(|data| data.get_temp::<MicTest>(mic_id()))
                .is_some();
            if !testing
                && widgets::pill_button(ui, look, "Test microphone", Some("mic"), Tone::Raised)
                    .clicked()
            {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        mic_id(),
                        MicTest {
                            meter: Arc::new(MicMeter::start()),
                            started: Instant::now(),
                            loudest: 0.0,
                        },
                    );
                });
            }
        },
    );

    ui.add_space(look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "diagnostics.logs",
        "Logs",
        "",
        true,
        |ui, page| {
            widgets::caption(
                ui,
                look,
                "If something goes wrong, the newest file here says what happened.",
            );
            widgets::path_row(ui, look, &page.paths.log_dir().display().to_string());
        },
    );
}

fn line(ui: &mut Ui, look: &Look, check: &Check) {
    let tint = tint(look, check.verdict);
    widgets::status_dot(ui, tint, format!("{}: {}", check.name, check.detail));
}

fn tint(look: &Look, verdict: Verdict) -> Color32 {
    let palette = &look.theme.palette;
    match verdict {
        Verdict::Good => color(palette.success),
        Verdict::Attention => color(palette.warning),
        Verdict::Bad => color(palette.danger),
        Verdict::Checking => look.ink_soft(),
    }
}

/// Every model program, key and local server, from what each provider last reported.
fn model_checks(catalog: &ModelCatalog) -> Vec<Check> {
    catalog
        .entries
        .iter()
        .map(|entry| {
            let (verdict, detail) = match &entry.status {
                None => (Verdict::Checking, t("Checking").to_owned()),
                Some(ProviderStatus::Ready { detail }) => (Verdict::Good, detail.clone()),
                Some(ProviderStatus::NeedsSetup { detail }) => (Verdict::Attention, detail.clone()),
                Some(ProviderStatus::Missing { detail }) => (Verdict::Bad, detail.clone()),
            };
            Check {
                group: "Models",
                name: entry.name.clone(),
                verdict,
                detail,
            }
        })
        .collect()
}

/** `make`'s checks, asked again only once they are older than `FRESH_FOR`.
The system is asked only while the page is on screen, not when Settings
search reads the page in the background. */
fn cached(ui: &Ui, key: &'static str, make: fn() -> Vec<Check>) -> Vec<Check> {
    let id = Id::unique(key);
    let kept = ui
        .ctx()
        .data(|data| data.get_temp::<(Instant, Vec<Check>)>(id));
    match kept {
        Some((at, checks)) if at.elapsed() < FRESH_FOR || !ui.is_visible() => checks,
        None if !ui.is_visible() => Vec::new(),
        _ => {
            let checks = make();
            ui.ctx()
                .data_mut(|data| data.insert_temp(id, (Instant::now(), checks.clone())));
            checks
        }
    }
}

fn voice_files() -> Vec<Check> {
    let found = dendri_voice::VoiceConfig::built_in()
        .ok()
        .and_then(|config| dendri_voice::voice_dir(&config));
    let files = match found {
        Some(dir) => Check {
            group: "Voice",
            name: t("Voice files").into(),
            verdict: Verdict::Good,
            detail: dir.display().to_string(),
        },
        None => Check {
            group: "Voice",
            name: t("Voice files").into(),
            verdict: Verdict::Bad,
            detail: t("Not found. Keep the voice folder next to dendri.exe.").into(),
        },
    };
    vec![files]
}

fn voice_checks(ui: &Ui, page: &PageContext<'_>) -> Vec<Check> {
    let mut checks = cached(ui, "diagnostics-voice", voice_files);
    let (verdict, detail) = match page.hearing.state() {
        HearingState::Ready => (Verdict::Good, t("Better hearing is installed").to_owned()),
        HearingState::Missing | HearingState::Unavailable => (
            Verdict::Good,
            t("Standard hearing. Better hearing can be added in Voice.").to_owned(),
        ),
        HearingState::Downloading { done, total } => (
            Verdict::Checking,
            tr!(
                "Downloading better hearing, {}%",
                done.saturating_mul(100) / total.max(1)
            ),
        ),
        HearingState::Failed(why) => (Verdict::Attention, why),
    };
    checks.push(Check {
        group: "Voice",
        name: t("Hearing").into(),
        verdict,
        detail,
    });
    checks
}

fn screen_checks() -> Vec<Check> {
    let mut checks = Vec::new();
    match dendri_desktop::displays() {
        Ok(displays) => {
            for display in displays {
                checks.push(Check {
                    group: "Screen",
                    name: tr!("Display {}", display.index + 1),
                    verdict: Verdict::Good,
                    detail: tr!(
                        "{}x{} at {}% scale{}",
                        display.width,
                        display.height,
                        (display.scale * 100.0).round(),
                        if display.primary { t(", main") } else { "" }
                    ),
                });
            }
        }
        Err(error) => checks.push(Check {
            group: "Screen",
            name: t("Displays").into(),
            verdict: Verdict::Bad,
            detail: error.to_string(),
        }),
    }
    let (verdict, detail) = if dendri_desktop::capture_exclusion_supported() {
        (
            Verdict::Good,
            "Dendri's windows are left out of screenshots",
        )
    } else {
        (
            Verdict::Attention,
            "Dendri hides its windows for a moment while it takes a screenshot",
        )
    };
    checks.push(Check {
        group: "Screen",
        name: t("Screenshots").into(),
        verdict,
        detail: t(detail).into(),
    });
    checks
}

/** The microphone line: untested until the user asks, then what the test
heard. The test lets the microphone go once it ends. */
fn mic_check(ui: &Ui) -> Check {
    let ctx = ui.ctx();
    let running = ctx.data(|data| data.get_temp::<MicTest>(mic_id()));
    let Some(mut test) = running else {
        let last = ctx.data(|data| data.get_temp::<Check>(result_id()));
        return last.unwrap_or(Check {
            group: "Microphone",
            name: t("Microphone").into(),
            verdict: Verdict::Checking,
            detail: t("Not tested yet").into(),
        });
    };
    test.loudest = test.loudest.max(test.meter.level());
    let done = test.started.elapsed() >= MIC_TEST;
    let device = test.meter.device();
    let result = match (&device, done) {
        (Some(Err(why)), _) => Some((Verdict::Bad, why.clone())),
        (Some(Ok(name)), true) if test.loudest >= HEARD_LEVEL => {
            Some((Verdict::Good, tr!("{} heard you", name)))
        }
        (Some(Ok(name)), true) => Some((
            Verdict::Attention,
            tr!(
                "{} works but heard nothing. Check that it is not muted.",
                name
            ),
        )),
        (None, true) => Some((Verdict::Bad, t("No microphone answered").into())),
        (_, false) => None,
    };
    match result {
        Some((verdict, detail)) => {
            let check = Check {
                group: "Microphone",
                name: t("Microphone").into(),
                verdict,
                detail,
            };
            ctx.data_mut(|data| {
                data.remove::<MicTest>(mic_id());
                data.insert_temp(result_id(), check.clone());
            });
            check
        }
        None => {
            ctx.request_repaint();
            ctx.data_mut(|data| data.insert_temp(mic_id(), test.clone()));
            Check {
                group: "Microphone",
                name: t("Microphone").into(),
                verdict: Verdict::Checking,
                detail: tr!(
                    "Listening, say something. Level {}%",
                    (test.loudest * 100.0).round()
                ),
            }
        }
    }
}

/// The checks as plain text, for pasting into a message.
fn report(checks: &[Check]) -> String {
    let mut text = format!("Dendri {} diagnostics\n", env!("CARGO_PKG_VERSION"));
    for check in checks {
        let mark = match check.verdict {
            Verdict::Good => "ok",
            Verdict::Attention => "needs attention",
            Verdict::Bad => "problem",
            Verdict::Checking => "not checked",
        };
        text.push_str(&format!(
            "[{}] {}, {}: {}\n",
            mark, check.group, check.name, check.detail
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_each_check_and_how_it_went() {
        let checks = [
            Check {
                group: "Models",
                name: "Ollama (on this computer)".into(),
                verdict: Verdict::Bad,
                detail: "Not running".into(),
            },
            Check {
                group: "Voice",
                name: "Voice files".into(),
                verdict: Verdict::Good,
                detail: "C:\\Dendri\\voice".into(),
            },
        ];
        let text = report(&checks);
        assert!(text.contains("[problem] Models, Ollama (on this computer): Not running"));
        assert!(text.contains("[ok] Voice, Voice files: C:\\Dendri\\voice"));
    }
}
