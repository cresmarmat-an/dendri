/*!
    What Dendri has learned about the user: every note, editable and deletable,
    a button to forget everything, and a switch to stop learning altogether.
*/
use dendri_agent::memory::{Note, MAX_NOTE_CHARS};
use dendri_core::i18n::t;
use dendri_core::tr;
use egui::{TextEdit, Ui};

use crate::page::{scratch, set_scratch, Page, PageContext};
use crate::widgets::{self, Tone};

/// Scratch key for the "really forget everything?" step.
const CONFIRM_CLEAR: &str = "memory.confirm-clear";
const ROW_BUTTON: f32 = 28.0;

pub fn register() -> Page {
    Page {
        id: "memory",
        title: "Memory",
        icon: "memory",
        order: 35,
        show,
    }
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let memory = page.memory;
    widgets::card(ui, look, |ui| {
        let mut enabled = memory.enabled();
        widgets::setting_row(
            ui,
            look,
            "Learn about me",
            "Dendri keeps short notes about how you like things done, on this computer only, and uses the ones that fit each request.",
            |ui| widgets::toggle(ui, look, &mut enabled),
        );
        if enabled != memory.enabled() {
            if let Err(error) = memory.set_enabled(enabled) {
                *page.notice = Some(error.to_string());
            }
        }
        widgets::caption(
            ui,
            look,
            "Never kept: passwords, keys, codes, card or account numbers, screenshots, or what you said word for word.",
        );
    });

    ui.add_space(look.theme.spacing.loose);
    let notes = memory.notes();
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, tr!("What Dendri remembers ({})", notes.len()));
        ui.add_space(look.theme.spacing.tight);
        if notes.is_empty() {
            widgets::caption(
                ui,
                look,
                "Nothing yet. Notes appear here as Dendri learns how you work.",
            );
            return;
        }
        for note in &notes {
            note_row(ui, page, note);
        }
        ui.add_space(look.theme.spacing.normal);
        clear_all(ui, page);
    });
}

/// One note as an editable line, with save and delete buttons.
fn note_row(ui: &mut Ui, page: &mut PageContext<'_>, note: &Note) {
    let look = page.look;
    let key = format!("memory.note.{}", note.id);
    let kept: String = scratch(ui, &key);
    let mut text = if kept.is_empty() {
        note.text.clone()
    } else {
        kept
    };
    // Right to left: the buttons sit at the end and the note takes the rest.
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let delete = widgets::icon_button(ui, look, "trash", ROW_BUTTON, Tone::Ghost, false)
            .on_hover_text(t("Forget this"));
        let changed = text != note.text;
        let save = changed
            && widgets::icon_button(ui, look, "check", ROW_BUTTON, Tone::Accent, false)
                .on_hover_text(t("Save"))
                .clicked();
        let width = ui.available_width();
        widgets::text_field(
            ui,
            look,
            TextEdit::singleline(&mut text)
                .char_limit(MAX_NOTE_CHARS)
                .desired_width(width),
        );
        if delete.clicked() {
            set_scratch(ui, &key, String::new());
            if let Err(error) = page.memory.forget(note.id) {
                *page.notice = Some(error.to_string());
            }
            return;
        }
        if save {
            match page.memory.edit(note.id, &text) {
                Ok(()) => text.clear(),
                Err(error) => *page.notice = Some(error.to_string()),
            }
        }
        set_scratch(ui, &key, text);
    });
    ui.add_space(look.theme.spacing.tight);
}

/// Forget everything, behind one confirmation.
fn clear_all(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let confirming: bool = scratch(ui, CONFIRM_CLEAR);
    if !confirming {
        if widgets::pill_button(ui, look, "Forget everything", Some("trash"), Tone::Raised)
            .clicked()
        {
            set_scratch(ui, CONFIRM_CLEAR, true);
        }
        return;
    }
    widgets::caption(ui, look, "This deletes every note. It cannot be undone.");
    ui.horizontal(|ui| {
        if widgets::pill_button(ui, look, "Forget everything", Some("trash"), Tone::Danger)
            .clicked()
        {
            set_scratch(ui, CONFIRM_CLEAR, false);
            if let Err(error) = page.memory.forget_all() {
                *page.notice = Some(error.to_string());
            }
        }
        if widgets::pill_button(ui, look, "Keep them", Some("close"), Tone::Ghost).clicked() {
            set_scratch(ui, CONFIRM_CLEAR, false);
        }
    });
}
