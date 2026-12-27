// Every task Dendri worked on: what was asked, each thing it did, and how it ended.
use chrono::Local;
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::when;
use egui::{RichText, Ui};

use crate::activity::{ActivitySettings, Ended, Record, Source};
use crate::look::{color, Look};
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};

/// Tasks shown at first, and added by each "Show more".
const SHOWN: usize = 40;
/// Scratch key for how many tasks to show.
const SHOWN_KEY: &str = "history.shown";
/// Scratch key for the task whose details are open: until the user opens or shuts one, the newest.
const OPEN_KEY: &str = "history.open";
/// Scratch key for the "really clear it?" step.
const CONFIRM_KEY: &str = "history.confirm-clear";
/// What stands where a text was left out.
const LEFT_OUT: &str = "Left out because it looked like a password, key or code.";

pub fn register() -> Page {
    Page {
        id: "history",
        title: "History",
        icon: "clock",
        order: 47,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let count = page.activity.len();
    widgets::card(ui, look, |ui| {
        let mut keep = page.get::<ActivitySettings>().keep;
        let before = keep;
        widgets::setting_row(
            ui,
            look,
            "Keep a history",
            "What you asked and everything Dendri clicked, typed and ran for it. It stays on this computer, without anything that looks like a password, key or code.",
            |ui| widgets::toggle(ui, look, &mut keep),
        );
        if keep != before {
            page.update::<ActivitySettings>(|settings| settings.keep = keep);
        }
        clear(ui, page, count);
    });
    // Tasks are the user's own words, not settings to search for.
    if !ui.is_visible() {
        return;
    }
    if count == 0 {
        ui.add_space(look.theme.spacing.loose);
        widgets::card(ui, look, |ui| {
            widgets::caption(ui, look, "Nothing yet. Each task shows here when it ends.");
        });
        return;
    }
    let shown = scratch::<usize>(ui, SHOWN_KEY).max(SHOWN);
    let today = Local::now().date_naive();
    let mut day_shown = None;
    let records = page.activity.newest(shown);
    let newest = records.first().map_or(0, |record| record.at);
    for record in records {
        let Some(at) = when::local(record.at) else {
            continue;
        };
        let day = at.date_naive();
        if day_shown != Some(day) {
            day_shown = Some(day);
            ui.add_space(look.theme.spacing.loose);
            widgets::heading(ui, look, when::day(day, today));
        }
        ui.add_space(look.theme.spacing.normal);
        widgets::card(ui, look, |ui| {
            task(
                ui,
                page,
                &record,
                &when::clock(at.time()),
                record.at == newest,
            );
        });
    }
    if count > shown {
        ui.add_space(look.theme.spacing.normal);
        if widgets::pill_button(ui, look, "Show more", Some("chevron"), Tone::Raised).clicked() {
            set_scratch(ui, SHOWN_KEY, shown + SHOWN);
        }
    }
}

/// One task: its heading, and what Dendri did while it is open.
fn task(ui: &mut Ui, page: &mut PageContext<'_>, record: &Record, time: &str, newest: bool) {
    let look = page.look;
    let opened: Option<Option<i64>> = scratch(ui, OPEN_KEY);
    let is_open = opened.map_or(newest, |open| open == Some(record.at));
    let key = format!("history.{}", record.at);
    let title = record
        .asked
        .as_deref()
        .map_or_else(|| t(LEFT_OUT).to_owned(), first_line);
    let (flip, _) = widgets::fold(
        ui,
        look,
        widgets::FoldHeading {
            key: &key,
            kind: widgets::FoldKind::List,
            title: title.into(),
            detail: summary(record, time).into(),
            open: is_open,
        },
        |_| {},
        |ui| details(ui, page, record),
    );
    if flip {
        set_scratch(ui, OPEN_KEY, Some((!is_open).then_some(record.at)));
    }
}

/// When it was, how it ended and how much it took, on one line.
fn summary(record: &Record, time: &str) -> String {
    let ended = t(match record.ended {
        Ended::Finished => "Finished",
        Ended::Stopped => "Stopped",
        Ended::Failed => "Did not work",
    });
    let actions = match record.actions.len() {
        0 => t("no actions").to_owned(),
        1 => t("1 action").to_owned(),
        many => tr!("{} actions", many),
    };
    let took = if record.took < 60 {
        tr!("{} s", record.took)
    } else {
        tr!("{} min {} s", record.took / 60, record.took % 60)
    };
    let mut parts = vec![time.to_owned(), ended.to_owned(), actions, took];
    match record.source {
        Source::Asked => {}
        Source::Workflow => parts.push(t("workflow").to_owned()),
        Source::Schedule => parts.push(t("on schedule").to_owned()),
    }
    parts.join(" \u{00B7} ")
}

fn details(ui: &mut Ui, page: &mut PageContext<'_>, record: &Record) {
    let look = page.look;
    if let Some(asked) = record.asked.as_deref().filter(|text| text.contains('\n')) {
        ui.label(RichText::new(asked).color(look.ink()));
        ui.add_space(look.theme.spacing.tight);
    }
    for action in &record.actions {
        let what = action.what.as_deref().unwrap_or(t(LEFT_OUT));
        let palette = &look.theme.palette;
        let (tint, text) = match &action.problem {
            None => (palette.success, what.to_owned()),
            Some(problem) if problem.is_empty() => (palette.danger, what.to_owned()),
            Some(problem) => (palette.danger, format!("{what} ({})", t(problem))),
        };
        widgets::status_line(ui, color(tint), RichText::new(text).color(look.ink_soft()));
    }
    answer(ui, look, record);
    ui.add_space(look.theme.spacing.tight);
    widgets::caption(ui, look, tr!("Model: {}", record.model));
    let Some(asked) = &record.asked else {
        return;
    };
    ui.add_space(look.theme.spacing.tight);
    ui.horizontal_wrapped(|ui| {
        if widgets::pill_button(ui, look, "Ask again", Some("send"), Tone::Raised).clicked() {
            page.command(Command::Draft(asked.clone()));
        }
        if widgets::pill_button(ui, look, "Copy", Some("copy"), Tone::Ghost).clicked() {
            ui.ctx().copy_text(as_text(record));
        }
    });
}

/// What Dendri said at the end, or what went wrong.
fn answer(ui: &mut Ui, look: &Look, record: &Record) {
    let reply = record.reply.as_deref().unwrap_or(t(LEFT_OUT));
    if reply.is_empty() {
        return;
    }
    ui.add_space(look.theme.spacing.tight);
    ui.label(RichText::new(t(reply)).color(look.ink()));
}

/// A task as plain text, to paste somewhere.
fn as_text(record: &Record) -> String {
    let mut text = record.asked.clone().unwrap_or_default();
    text.push('\n');
    for action in &record.actions {
        text.push_str("- ");
        text.push_str(action.what.as_deref().unwrap_or(t(LEFT_OUT)));
        text.push('\n');
    }
    text.push_str(record.reply.as_deref().unwrap_or_default());
    text
}

/// The first line of a request, for its heading.
fn first_line(asked: &str) -> String {
    let mut lines = asked.lines();
    let first = lines.next().unwrap_or_default().to_owned();
    if lines.next().is_some() {
        format!("{first} \u{2026}")
    } else {
        first
    }
}

/// Clears the history, behind one confirmation.
fn clear(ui: &mut Ui, page: &mut PageContext<'_>, count: usize) {
    let look = page.look;
    let confirming: bool = scratch(ui, CONFIRM_KEY);
    widgets::setting_row(
        ui,
        look,
        "Clear the history",
        match count {
            0 => t("Nothing is kept yet.").to_owned(),
            1 => t("1 task is kept.").to_owned(),
            many => tr!("{} tasks are kept.", many),
        },
        |ui| {
            ui.add_enabled_ui(count > 0 && !confirming, |ui| {
                if widgets::pill_button(ui, look, "Clear", Some("trash"), Tone::Raised).clicked() {
                    set_scratch(ui, CONFIRM_KEY, true);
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
        "This deletes every task here. It cannot be undone.",
    );
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Clear it", Some("trash"), Tone::Danger).clicked() {
            set_scratch(ui, CONFIRM_KEY, false);
            if let Err(error) = page.activity.clear() {
                tracing::warn!(%error, "could not delete the history");
                *page.notice = Some(tr!("The history could not be deleted: {}", error));
            }
        }
        if widgets::pill_button(ui, look, "Keep it", Some("close"), Tone::Ghost).clicked() {
            set_scratch(ui, CONFIRM_KEY, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Action;

    fn record() -> Record {
        Record {
            at: 0,
            took: 75,
            source: Source::Schedule,
            asked: Some("sort my Downloads\nby type".into()),
            model: "Sonnet".into(),
            actions: vec![
                Action {
                    tool: "click".into(),
                    what: Some("Click \"Sort\"".into()),
                    problem: None,
                },
                Action {
                    tool: "type_text".into(),
                    what: None,
                    problem: None,
                },
            ],
            reply: Some("Sorted.".into()),
            ended: Ended::Finished,
        }
    }

    #[test]
    fn a_task_reads_as_one_line_and_as_plain_text() {
        let record = record();
        assert_eq!(
            summary(&record, "3:05 PM"),
            "3:05 PM \u{00B7} Finished \u{00B7} 2 actions \u{00B7} 1 min 15 s \u{00B7} on schedule"
        );
        assert_eq!(first_line("sort it"), "sort it");
        assert_eq!(first_line("sort it\nnow"), "sort it \u{2026}");
        let text = as_text(&record);
        assert!(text.starts_with("sort my Downloads\nby type\n- Click \"Sort\"\n- Left out"));
        assert!(text.ends_with("Sorted."));
    }
}
