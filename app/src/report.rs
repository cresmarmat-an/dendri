/*!
    The report a user pastes when something is wrong: the version, the system,
    every check and the last problems from the logs. It is always in English,
    names no folder of the user's, and goes nowhere until the user pastes it.
*/

use std::path::Path;

use dendri_agent::memory::looks_secret;
use dendri_core::i18n::{in_language, ENGLISH};

use crate::checkup;
use crate::page::PageContext;

/// Where a new problem is written, in the project's repository.
pub const NEW_ISSUE: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/issues/new?template=problem.md"
);
/// Most lines taken from the logs.
const MOST_LINES: usize = 40;
/// Longest log line kept, in characters.
const LONGEST_LINE: usize = 400;
/// Lines worth reporting: problems, and what draws the windows.
const WORTH_REPORTING: [&str; 3] = [" WARN ", " ERROR ", "graphics adapter"];

/// The whole report.
pub fn text(page: &PageContext<'_>) -> String {
    let mut checks = in_language(ENGLISH, || {
        let mut checks = checkup::models(page.catalog);
        checks.extend(checkup::voice_files());
        checks.push(checkup::hearing(page.hearing));
        checks.extend(checkup::screens());
        checks.push(checkup::tools(page.bridge_error));
        checks.push(checkup::saved_data(page.saved));
        checks
    });
    checks.retain(|check| !looks_secret(&check.detail));
    let mut report = format!(
        "Dendri {} on {}{}\n\n{}",
        env!("CARGO_PKG_VERSION"),
        dendri_desktop::this_system::name(),
        if dendri_core::in_package() {
            ", from the Microsoft Store"
        } else {
            ""
        },
        checkup::as_text(&checks)
    );
    let lines = log_lines(&page.paths.log_dir());
    if !lines.is_empty() {
        report.push_str("\nFrom the log:\n");
        report.push_str(&lines.join("\n"));
        report.push('\n');
    }
    without_home(&report, home().as_deref())
}

/// The newest lines worth reporting from this start's log.
fn log_lines(folder: &Path) -> Vec<String> {
    let text = std::fs::read(folder.join(crate::LOG_FILE)).unwrap_or_default();
    worth_reporting(&String::from_utf8_lossy(&text))
}

fn worth_reporting(log: &str) -> Vec<String> {
    let mut lines: Vec<String> = log
        .lines()
        .rev()
        .filter(|line| WORTH_REPORTING.iter().any(|mark| line.contains(mark)))
        .filter(|line| !looks_secret(line))
        .take(MOST_LINES)
        .map(|line| line.chars().take(LONGEST_LINE).collect())
        .collect();
    lines.reverse();
    lines
}

fn home() -> Option<String> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(variable).ok()
}

/** `report` with the user's home folder written as `~`, because its name is
usually the user's own. Windows paths ignore case and may be escaped. */
fn without_home(report: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|home| home.len() > 1) else {
        return report.to_owned();
    };
    let escaped = home.replace('\\', "\\\\");
    [escaped.as_str(), home]
        .iter()
        .fold(report.to_owned(), |text, folder| {
            replace_any_case(&text, folder, "~")
        })
}

/// Replaces every `find` in `text`, whatever its ASCII case.
fn replace_any_case(text: &str, find: &str, with: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let find = find.to_ascii_lowercase();
    let mut replaced = String::with_capacity(text.len());
    let mut from = 0;
    // ASCII lowercasing keeps every byte's place, so indexes fit both texts.
    for (at, _) in lower.match_indices(&find) {
        replaced.push_str(&text[from..at]);
        replaced.push_str(with);
        from = at + find.len();
    }
    replaced.push_str(&text[from..]);
    replaced
}

#[cfg(test)]
mod tests {
    use dendri_core::Shade;

    use super::*;
    use crate::page_stage::Stage;

    #[test]
    fn the_report_is_in_english_and_names_the_checks() {
        let mut stage = Stage::new("report", Shade::Light);
        stage.fill_catalog();
        let text = in_language("fil", || text(&stage.page()));
        assert!(text.starts_with(concat!("Dendri ", env!("CARGO_PKG_VERSION"), " on ")));
        assert!(
            text.contains("[ok] Models, Claude (Claude Code CLI)"),
            "{text}"
        );
        assert!(text.contains("Voice files"), "{text}");
    }

    #[test]
    fn the_home_folder_is_never_named() {
        let report = "C:\\Users\\Ana\\x and c:\\users\\ana\\y and \"C:\\\\Users\\\\Ana\\\\z\"";
        assert_eq!(
            without_home(report, Some("C:\\Users\\Ana")),
            "~\\x and ~\\y and \"~\\\\z\""
        );
        assert_eq!(without_home("nothing", Some("/")), "nothing");
        assert_eq!(without_home("nothing", None), "nothing");
    }

    #[test]
    fn only_problems_and_the_graphics_line_are_taken_from_the_log() {
        let mut log = String::from(
            "2026-12-27T01:00:00Z  INFO dendri: graphics adapter backend=Dx12\n\
             2026-12-27T01:00:01Z  INFO dendri: heard something private\n\
             2026-12-27T01:00:02Z  WARN dendri: the api key was refused\n",
        );
        for number in 0..MOST_LINES {
            log.push_str(&format!(
                "2026-12-27T01:00:03Z ERROR dendri: problem {number}\n"
            ));
        }
        let lines = worth_reporting(&log);
        assert_eq!(lines.len(), MOST_LINES);
        assert!(lines[0].ends_with("problem 0"));
        let short = worth_reporting(&log.lines().take(3).collect::<Vec<_>>().join("\n"));
        assert_eq!(short.len(), 1);
        assert!(short[0].contains("graphics adapter"));
    }
}
