// What Dendri will remind the user of, and when.
use dendri_agent::plans::{said, timing, Reminder};
use dendri_core::i18n::t;
use dendri_core::tr;
use dendri_desktop::when;
use egui::{RichText, TextEdit, Ui};

use crate::page::{scratch, set_scratch, Page, PageContext};
use crate::widgets::{self, Tone};

/// Where the new reminder is kept while it is typed.
const TYPED: &str = "reminders.typed";
/// Where a problem with it is kept.
const PROBLEM: &str = "reminders.problem";

pub fn register() -> Page {
    Page {
        id: "reminders",
        title: "Reminders",
        icon: "bell",
        order: 46,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Reminders");
        widgets::caption(
            ui,
            look,
            "Ask Dendri, such as \"remind me at 3 to call Mom\", or write one here. Dendri has to be open to remind you.",
        );
        ui.add_space(look.theme.spacing.normal);
        new_reminder(ui, page);
    });

    let reminders = page.reminders.all();
    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        if reminders.is_empty() {
            widgets::caption(ui, look, "No reminders yet.");
        }
        let mut removed = None;
        for reminder in &reminders {
            widgets::setting_row(ui, look, reminder.text.clone(), times(reminder), |ui| {
                let delete = widgets::icon_button(ui, look, "trash", 28.0, Tone::Ghost, false);
                if delete.on_hover_text(t("Delete")).clicked() {
                    removed = Some(reminder.id);
                }
            });
        }
        if let Some(Err(error)) = removed.map(|id| page.reminders.remove(id)) {
            *page.notice = Some(t(&error.to_string()).to_owned());
        }
    });
}

/// A line to write a reminder in, read the way Dendri reads a request.
fn new_reminder(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let mut typed: String = scratch(ui, TYPED);
    let before = typed.clone();
    let field = widgets::text_field(
        ui,
        look,
        TextEdit::singleline(&mut typed).hint_text(t("Call Mom tomorrow at 3 PM")),
    );
    let submitted = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    ui.add_space(look.theme.spacing.normal);
    let add_button = widgets::pill_button(ui, look, "Add", Some("plus"), Tone::Accent);
    let entered = submitted || add_button.clicked();
    if typed != before {
        set_scratch(ui, PROBLEM, String::new());
    }
    if entered && !typed.trim().is_empty() {
        match add(page, &typed) {
            Ok(()) => {
                typed.clear();
                set_scratch(ui, PROBLEM, String::new());
            }
            Err(problem) => set_scratch(ui, PROBLEM, problem),
        }
    }
    set_scratch(ui, TYPED, typed);
    let problem: String = scratch(ui, PROBLEM);
    if !problem.is_empty() {
        ui.add_space(look.theme.spacing.tight);
        ui.label(RichText::new(problem).color(crate::look::color(look.theme.palette.danger)));
    }
}

fn add(page: &PageContext<'_>, typed: &str) -> Result<(), String> {
    let now = when::now();
    let said = said::reminder(typed, now)
        .or_else(|| said::reminder(&format!("remind me to {}", typed.trim()), now))
        .ok_or_else(|| {
            t("Say what and when, such as \"Call Mom tomorrow at 3 PM\" or \"Water the plants every Friday at 5 PM\".").to_owned()
        })?;
    page.reminders
        .add(&said.text, said.timing, now)
        .map(|_| ())
        .map_err(|error| t(&error.to_string()).to_owned())
}

/// When it rings, and its next time when that is not the whole story.
fn times(reminder: &Reminder) -> String {
    let today = when::today();
    let next = when::moment(reminder.next, today);
    if reminder.timing.repeats() {
        let often = timing::in_words(&reminder.timing, today);
        return tr!("{}. Next: {}.", often, next);
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_stage::Stage;
    use dendri_core::Shade;

    #[test]
    fn a_reminder_is_added_as_it_would_be_said() {
        let mut stage = Stage::new("reminders-add", Shade::Light);
        let page = stage.page();
        add(&page, "Call Mom tomorrow at 3 PM").expect("a reminder");
        add(&page, "remind me every Friday at 5 pm to water the plants").expect("a reminder");
        let all = page.reminders.all();
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|reminder| reminder.text == "Call Mom"));
        assert!(all.iter().any(|reminder| times(reminder).contains("Next:")));
        assert!(add(&page, "Call Mom").is_err(), "no time");
    }
}
