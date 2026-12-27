// Choices that both Settings and the welcome window offer.
use dendri_agent::AgentSettings;
use dendri_core::i18n;
use egui::{ComboBox, Ui};

use crate::look::Look;
use crate::page::{Command, PageContext};
use crate::picker::{self, Picked};
use crate::ui_settings::{LookChoice, UiSettings};
use crate::widgets;

/// Light, dark or whatever Windows uses.
pub fn shade_row(ui: &mut Ui, look: &Look, settings: &mut UiSettings) {
    widgets::setting_row(ui, look, "Look", "Auto follows Windows.", |ui| {
        widgets::segmented(
            ui,
            look,
            &mut settings.look,
            &[
                (LookChoice::Light, "Light"),
                (LookChoice::Dark, "Dark"),
                (LookChoice::System, "Auto"),
            ],
        )
    });
}

/// The language of every menu and message.
pub fn language_row(ui: &mut Ui, look: &Look, settings: &mut UiSettings) {
    widgets::setting_row(
        ui,
        look,
        "Language",
        "For Dendri's menus and messages. It understands and answers in the language you use with it either way.",
        |ui| {
            let current = i18n::languages()
                .iter()
                .find(|language| language.code == settings.language)
                .map_or(i18n::ENGLISH, |language| language.name.as_str());
            ComboBox::from_id_salt("interface-language")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for language in i18n::languages() {
                        ui.selectable_value(
                            &mut settings.language,
                            language.code.to_owned(),
                            &language.name,
                        );
                    }
                });
        },
    );
}

/// Every provider with the models it reported, to choose one from.
pub fn model_choice(ui: &mut Ui, page: &mut PageContext<'_>) {
    let agent: AgentSettings = page.get();
    let folds = page.get::<UiSettings>().folds;
    match picker::model_list(ui, page.look, page.catalog, &agent, &folds) {
        Some(Picked::Model(choice)) => page.update::<AgentSettings>(|settings| {
            settings.provider = choice.provider;
            settings.model = choice.model;
        }),
        Some(Picked::LookAgain) => page.command(Command::RefreshModels),
        Some(Picked::Fold { key, open }) => page.update::<UiSettings>(|settings| {
            settings.folds.insert(key, open);
        }),
        None => {}
    }
}
