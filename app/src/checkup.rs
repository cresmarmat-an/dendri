/*!
    What Dendri finds on this computer, one check at a time: model programs,
    keys and local servers, voice files, hearing, displays and its own tools.
    Settings, Diagnostics shows the checks and a problem report lists them.
*/

use dendri_agent::ProviderStatus;
use dendri_core::{i18n::t, tr};

use crate::hearing_download::{HearingDownload, HearingState};
use crate::saved_data::SavedData;
use crate::state::ModelCatalog;

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Attention,
    Bad,
    Checking,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub group: &'static str,
    pub name: String,
    pub verdict: Verdict,
    pub detail: String,
}

/// Every model program, key and local server, from what each provider last reported.
pub fn models(catalog: &ModelCatalog) -> Vec<Check> {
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

/// Whether CLI agents can reach Dendri's tools.
pub fn tools(bridge_error: Option<&str>) -> Check {
    Check {
        group: "Tools",
        name: t("Tools for Claude Code, Codex and Antigravity").into(),
        verdict: if bridge_error.is_some() {
            Verdict::Bad
        } else {
            Verdict::Good
        },
        detail: bridge_error.unwrap_or(t("Ready")).to_owned(),
    }
}

/// Whether what Dendri keeps for good can be read and written, and how big it is.
pub fn saved_data(saved: &SavedData) -> Check {
    let (verdict, detail) = match (&saved.problem, saved.archive.size()) {
        (None, Ok(bytes)) => (Verdict::Good, megabytes(bytes)),
        (None, Err(error)) => (Verdict::Bad, error.to_string()),
        (Some(problem), _) => (Verdict::Bad, not_lasting(problem)),
    };
    Check {
        group: "Saved data",
        name: t("Notes, conversation and history").into(),
        verdict,
        detail,
    }
}

/// What the user hears when `problem` kept the saved data from opening.
pub fn not_lasting(problem: &str) -> String {
    tr!(
        "Dendri could not open its saved data, so nothing new is kept once it closes: {}",
        problem
    )
}

fn megabytes(bytes: u64) -> String {
    tr!("{} MB", format!("{:.1}", bytes as f64 / 1_048_576.0))
}

/// Whether Dendri's own voice and hearing are beside the program.
pub fn voice_files() -> Vec<Check> {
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

/// Which recognizer Dendri hears with, and where its download stands.
pub fn hearing(hearing: &HearingDownload) -> Check {
    let (verdict, detail) = match hearing.state() {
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
    Check {
        group: "Voice",
        name: t("Hearing").into(),
        verdict,
        detail,
    }
}

/// The displays, and how Dendri stays out of screenshots.
pub fn screens() -> Vec<Check> {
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

/// The checks as plain text, one a line.
pub fn as_text(checks: &[Check]) -> String {
    let mut text = String::new();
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
    fn the_text_names_each_check_and_how_it_went() {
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
        let text = as_text(&checks);
        assert!(text.contains("[problem] Models, Ollama (on this computer): Not running"));
        assert!(text.contains("[ok] Voice, Voice files: C:\\Dendri\\voice"));
    }
}
