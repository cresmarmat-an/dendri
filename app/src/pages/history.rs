// Every task Dendri worked on: what was asked, each thing it did, and how it ended.
use dendri_agent::archive::tasks::Kept;
use dendri_agent::archive::ArchiveError;
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::when;
use egui::{RichText, Ui};

use crate::activity::{ActivitySettings, Ended, KeepFor, Record, Source};
use crate::checkup;
use crate::look::{color, Look};
use crate::page::{scratch, search_field, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};

/// Tasks shown at first, and added by each "Show more".
const SHOWN: usize = 40;
/// Scratch key for how many tasks to show.
const SHOWN_KEY: &str = "history.shown";
/// Scratch key for the task whose details are open: until the user opens or shuts one, the newest.
const OPEN_KEY: &str = "history.open";
/// Scratch key for the "really clear it?" step.
const CONFIRM_KEY: &str = "history.confirm-clear";
/// Scratch key for a shorter time that waits for a yes, with how many tasks it deletes.
const SHORTER_KEY: &str = "history.shorter";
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
        choices(ui, page, count);
        clear(ui, page, count);
        if let Some(problem) = &page.saved.problem {
            widgets::caption(ui, look, checkup::not_lasting(problem));
        }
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
    ui.add_space(look.theme.spacing.loose);
    let words = search_field(ui, look, "history.search", "Search your history");
    tasks(ui, page, &words);
}

/// What is kept, for how long, and whether Dendri may look in it.
fn choices(ui: &mut Ui, page: &mut PageContext<'_>, count: usize) {
    let look = page.look;
    let before: ActivitySettings = page.get();
    let mut kept = before.clone();
    widgets::setting_row(
        ui,
        look,
        "Keep a history",
        "What you asked and everything Dendri clicked, typed and ran for it. It stays on this computer, without anything that looks like a password, key or code.",
        |ui| widgets::toggle(ui, look, &mut kept.keep),
    );
    widgets::setting_row(
        ui,
        look,
        "Let Dendri look things up here",
        "Ask \"what was that file last month?\" and Dendri searches these tasks. Only the parts that fit your question go to your AI.",
        |ui| widgets::toggle(ui, look, &mut kept.look_up),
    );
    widgets::setting_row(
        ui,
        look,
        "Keep tasks for",
        "Older ones are deleted when Dendri starts and after each task.",
        |ui| widgets::segmented(ui, look, &mut kept.keep_for, &KeepFor::ALL),
    );
    if kept.keep_for != before.keep_for {
        let too_old = page.activity.too_old(kept.keep_for, when::seconds_now());
        set_scratch(
            ui,
            SHORTER_KEY,
            (too_old > 0).then_some((kept.keep_for, too_old)),
        );
        if too_old > 0 {
            // Nothing is deleted until the user says so below.
            kept.keep_for = before.keep_for;
        }
    }
    if before.keep && !kept.keep && count > 0 {
        // Off keeps no more tasks; whether the ones here go too is the user's to say.
        set_scratch(ui, CONFIRM_KEY, true);
    }
    if kept != before {
        page.update::<ActivitySettings>(|settings| *settings = kept);
    }
    shorter(ui, page);
}

/// Asks before a shorter time deletes tasks that are kept now.
fn shorter(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let Some((keep_for, too_old)) = scratch::<Option<(KeepFor, usize)>>(ui, SHORTER_KEY) else {
        return;
    };
    widgets::caption(
        ui,
        look,
        match too_old {
            1 => t("This deletes 1 older task. It cannot be undone.").to_owned(),
            many => tr!("This deletes {} older tasks. It cannot be undone.", many),
        },
    );
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Delete older tasks", Some("trash"), Tone::Danger)
            .clicked()
        {
            set_scratch(ui, SHORTER_KEY, None::<(KeepFor, usize)>);
            page.update::<ActivitySettings>(|settings| settings.keep_for = keep_for);
            let deleted = page.activity.tidy(keep_for, when::seconds_now());
            report(page, deleted);
        }
        if widgets::pill_button(ui, look, "Keep them", Some("close"), Tone::Ghost).clicked() {
            set_scratch(ui, SHORTER_KEY, None::<(KeepFor, usize)>);
        }
    });
}

/// Tells the user when tasks could not be deleted.
fn report(page: &mut PageContext<'_>, deleted: Result<(), ArchiveError>) {
    if let Err(error) = deleted {
        tracing::warn!(%error, "could not delete from the history");
        *page.notice = Some(tr!("The history could not be deleted: {}", error));
    }
}

/// The tasks that hold `words`, the newest first, a day at a time.
fn tasks(ui: &mut Ui, page: &mut PageContext<'_>, words: &str) {
    let look = page.look;
    let most = scratch::<usize>(ui, SHOWN_KEY).max(SHOWN);
    let shown = page.activity.shown(words, most);
    if !words.trim().is_empty() {
        ui.add_space(look.theme.spacing.tight);
        let found = match shown.fitting {
            0 => t("Nothing fits that.").to_owned(),
            1 => t("1 task fits.").to_owned(),
            many => tr!("{} tasks fit.", many),
        };
        widgets::caption(ui, look, found);
    }
    let today = when::today();
    let mut day_shown = None;
    let newest = shown.tasks.first().map(|kept| kept.id);
    for kept in &shown.tasks {
        let Some(at) = when::local(kept.task.at) else {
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
            task(ui, page, kept, &when::clock(at.time()), newest);
        });
    }
    if shown.fitting > most {
        ui.add_space(look.theme.spacing.normal);
        if widgets::pill_button(ui, look, "Show more", Some("chevron"), Tone::Raised).clicked() {
            set_scratch(ui, SHOWN_KEY, most + SHOWN);
        }
    }
}

/// One task: its heading, and what Dendri did while it is open.
fn task(ui: &mut Ui, page: &mut PageContext<'_>, kept: &Kept, time: &str, newest: Option<i64>) {
    let look = page.look;
    let record = &kept.task;
    let opened: Option<Option<i64>> = scratch(ui, OPEN_KEY);
    let is_open = opened.unwrap_or(newest) == Some(kept.id);
    let key = format!("history.{}", kept.id);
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
        |ui| details(ui, page, kept),
    );
    if flip {
        set_scratch(ui, OPEN_KEY, Some((!is_open).then_some(kept.id)));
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

fn details(ui: &mut Ui, page: &mut PageContext<'_>, kept: &Kept) {
    let look = page.look;
    let record = &kept.task;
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
    ui.add_space(look.theme.spacing.tight);
    ui.horizontal_wrapped(|ui| {
        if let Some(asked) = &record.asked {
            if widgets::pill_button(ui, look, "Ask again", Some("send"), Tone::Raised).clicked() {
                page.command(Command::Draft(asked.clone()));
            }
            if widgets::pill_button(ui, look, "Copy", Some("copy"), Tone::Ghost).clicked() {
                ui.ctx().copy_text(as_text(record));
            }
        }
        if widgets::pill_button(ui, look, "Delete", Some("trash"), Tone::Ghost).clicked() {
            let deleted = page.activity.delete(kept.id);
            report(page, deleted);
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
            let cleared = page.activity.clear();
            report(page, cleared);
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
