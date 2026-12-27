// What Dendri finds on this computer: model programs, local servers, keys, microphone, voice files and screen.
use dendri_core::{i18n::t, tr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dendri_desktop::mic::MicMeter;
use egui::{Color32, Id, Ui};

use crate::checkup::{self, Check, Verdict};
use crate::look::{color, Look};
use crate::page::{fold_card, Command, Page, PageContext};
use crate::report;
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
    let mut checks = checkup::models(page.catalog);
    checks.extend(cached(ui, "diagnostics-voice", checkup::voice_files));
    checks.push(checkup::hearing(page.hearing));
    checks.extend(cached(ui, "diagnostics-screen", checkup::screens));
    checks.push(checkup::tools(page.bridge_error));
    checks.push(checkup::saved_data(page.saved));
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
                ui.ctx().copy_text(report::text(page));
                *page.notice = Some("Copied. Paste it wherever you need help.".into());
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
