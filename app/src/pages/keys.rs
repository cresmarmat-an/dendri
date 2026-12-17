// Your own API keys. Keys go to the system credential store, never the settings file.
use dendri_agent::{keys, AgentSettings, ByokProfile, ProviderStatus};
use egui::{ComboBox, TextEdit, Ui};

use crate::look::color;
use crate::page::{scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "keys",
        title: "API keys",
        icon: "key",
        order: 30,
        show,
    }
}

/// The add-a-key form, kept between frames.
#[derive(Clone, Default)]
struct Draft {
    name: String,
    format: String,
    base_url: String,
    key: String,
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let agent: AgentSettings = page.get();
    let formats = dendri_agent::api_formats();

    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Your keys");
        widgets::caption(
            ui,
            look,
            "Each key becomes a provider in the model picker, listing the models its API reports.",
        );
        ui.add_space(look.theme.spacing.normal);
        if agent.byok.is_empty() {
            widgets::caption(ui, look, "No keys yet.");
        }
        let mut removed = None;
        for profile in &agent.byok {
            ui.horizontal(|ui| {
                let label = formats
                    .iter()
                    .find(|format| format.id == profile.format)
                    .map_or(profile.format.as_str(), |format| format.label);
                let provider_id = format!("byok:{}", profile.id);
                let status = page
                    .catalog
                    .entries
                    .iter()
                    .find(|entry| entry.id == provider_id)
                    .and_then(|entry| entry.status.as_ref());
                let tint = match status {
                    Some(ProviderStatus::Ready { .. }) => color(look.theme.palette.success),
                    Some(_) => color(look.theme.palette.warning),
                    None => look.ink_faint(),
                };
                widgets::status_dot(ui, tint, format!("{}  ·  {label}", profile.name));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, look, "trash", 30.0, Tone::Ghost, false)
                        .on_hover_text("Remove this key")
                        .clicked()
                    {
                        removed = Some(profile.id.clone());
                    }
                });
            });
        }
        if let Some(id) = removed {
            if let Err(error) = keys::delete(&id) {
                *page.notice = Some(error.to_string());
            }
            page.update::<AgentSettings>(|settings| {
                settings.byok.retain(|profile| profile.id != id)
            });
            page.command(Command::RebuildProviders);
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "Add a key");
        ui.add_space(look.theme.spacing.normal);
        let mut draft: Draft = scratch(ui, "keys.draft");
        if draft.format.is_empty() {
            if let Some(first) = formats.first() {
                draft.format = first.id.to_owned();
            }
        }
        let selected = formats.iter().find(|format| format.id == draft.format);
        widgets::setting_row(ui, look, "API", "The kind of API the key is for.", |ui| {
            ComboBox::from_id_salt("keys.format")
                .selected_text(selected.map_or("", |format| format.label))
                .show_ui(ui, |ui| {
                    for format in &formats {
                        ui.selectable_value(&mut draft.format, format.id.to_owned(), format.label);
                    }
                })
        });
        let default_url = selected.map_or("", |format| format.default_base_url);
        let key_hint = selected.map_or("", |format| format.key_hint);
        widgets::setting_row(ui, look, "Name", "Shown in the model picker.", |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut draft.name)
                    .hint_text("My key")
                    .desired_width(240.0),
            )
        });
        widgets::setting_row(
            ui,
            look,
            "Address",
            "Change it for compatible services or a local server.",
            |ui| {
                widgets::text_field(
                    ui,
                    look,
                    TextEdit::singleline(&mut draft.base_url)
                        .hint_text(default_url)
                        .desired_width(240.0),
                )
            },
        );
        widgets::setting_row(ui, look, "Key", key_hint, |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut draft.key)
                    .password(true)
                    .desired_width(240.0),
            )
        });
        ui.add_space(look.theme.spacing.tight);
        let ready = !draft.key.trim().is_empty() && selected.is_some();
        let save = ui
            .add_enabled_ui(ready, |ui| {
                widgets::pill_button(ui, look, "Save key", Some("plus"), Tone::Accent)
            })
            .inner;
        if save.clicked() && ready {
            let profile = ByokProfile {
                id: new_profile_id(),
                name: if draft.name.trim().is_empty() {
                    selected.map_or("API key", |format| format.label).to_owned()
                } else {
                    draft.name.trim().to_owned()
                },
                format: draft.format.clone(),
                base_url: draft.base_url.trim().to_owned(),
            };
            match keys::save(&profile.id, draft.key.trim()) {
                Ok(()) => {
                    page.update::<AgentSettings>(|settings| settings.byok.push(profile));
                    page.command(Command::RebuildProviders);
                    draft = Draft::default();
                }
                Err(error) => *page.notice = Some(error.to_string()),
            }
        }
        set_scratch(ui, "keys.draft", draft);
    });
}

/// A unique id from the clock, which is enough for profiles made by hand.
fn new_profile_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{nanos:x}")
}
