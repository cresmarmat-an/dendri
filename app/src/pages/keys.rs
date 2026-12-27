/*!
    Providers you set up yourself: a well-known service with your key, any
    other API by its address, or any command-line program. Keys go to the
    system credential store, never the settings file. Services come from
    `provider_presets.toml` in dendri-agent, so a new one is a new entry there.
*/

use dendri_core::i18n::t;
use std::collections::BTreeMap;

use dendri_agent::profiles::{presets, ProviderPreset};
use dendri_agent::{keys, AgentSettings, ByokProfile, CliOutput, CustomCli, ProviderStatus};
use egui::{ComboBox, TextEdit, Ui};

use crate::look::color;
use crate::page::{fold_card, scratch, set_scratch, Command, Page, PageContext};
use crate::widgets::{self, Tone};

pub fn register() -> Page {
    Page {
        id: "keys",
        title: "Providers",
        icon: "key",
        order: 30,
        show,
    }
}

/// Where the form's key and API come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    /// A well-known service: pick it and paste a key.
    #[default]
    Service,
    /// Any API by its address, format, headers and model names.
    AnyApi,
    /// Any command-line program.
    Program,
}

/// How a program's reply is read, as the form offers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OutputChoice {
    #[default]
    Text,
    JsonLines,
}

/// The add-a-provider form, kept between frames.
#[derive(Clone, Default)]
struct Draft {
    kind: Kind,
    preset: String,
    name: String,
    format: String,
    base_url: String,
    key: String,
    /// One `Name: value` per line.
    headers: String,
    /// One model name per line.
    models: String,
    program: String,
    /// One argument per line.
    args: String,
    /// One argument per line.
    models_args: String,
    output: OutputChoice,
    text_pointer: String,
}

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let agent: AgentSettings = page.get();
    fold_card(
        ui,
        page,
        "providers.saved",
        "Your providers",
        "Each one shows in Settings > Models with the models it reports.",
        true,
        |ui, page| saved(ui, page, &agent),
    );
    ui.add_space(page.look.theme.spacing.loose);
    fold_card(
        ui,
        page,
        "providers.add",
        "Add a provider",
        "Pick a service and paste its key, or set up any API or program.",
        true,
        add_form,
    );
}

/// The saved keys and programs, each with its state and a remove button.
fn saved(ui: &mut Ui, page: &mut PageContext<'_>, agent: &AgentSettings) {
    let look = page.look;
    if agent.byok.is_empty() && agent.custom_clis.is_empty() {
        widgets::caption(ui, look, "None yet.");
        return;
    }
    let formats = dendri_agent::api_formats();
    let mut removed_key = None;
    let mut removed_program = None;
    for profile in &agent.byok {
        let label = formats
            .iter()
            .find(|format| format.id == profile.format)
            .map_or(profile.format.as_str(), |format| format.label);
        let provider_id = format!("byok:{}", profile.id);
        if saved_row(
            ui,
            page,
            &provider_id,
            &format!("{}  ·  {label}", profile.name),
        ) {
            removed_key = Some(profile.id.clone());
        }
    }
    for program in &agent.custom_clis {
        let provider_id = format!("cli:{}", program.id);
        let line = format!("{}  ·  {}", program.name, program.program);
        if saved_row(ui, page, &provider_id, &line) {
            removed_program = Some(program.id.clone());
        }
    }
    if let Some(id) = removed_key {
        if let Err(error) = keys::delete(&id) {
            *page.notice = Some(error.to_string());
        }
        page.update::<AgentSettings>(|settings| settings.byok.retain(|profile| profile.id != id));
        page.command(Command::RebuildProviders);
    }
    if let Some(id) = removed_program {
        page.update::<AgentSettings>(|settings| {
            settings.custom_clis.retain(|program| program.id != id)
        });
        page.command(Command::RebuildProviders);
    }
}

/// One saved provider; returns true when the user removes it.
fn saved_row(ui: &mut Ui, page: &PageContext<'_>, provider_id: &str, line: &str) -> bool {
    let look = page.look;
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
    let mut removed = false;
    ui.horizontal(|ui| {
        widgets::status_dot(ui, tint, line);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            removed = widgets::icon_button(ui, look, "trash", 30.0, Tone::Ghost, false)
                .on_hover_text(t("Remove it"))
                .clicked();
        });
    });
    removed
}

fn add_form(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    let presets = presets();
    let mut draft: Draft = scratch(ui, "keys.draft");
    if draft.preset.is_empty() {
        if let Some(first) = presets.first() {
            draft.preset.clone_from(&first.id);
        }
    }
    let before = draft.kind;
    widgets::segmented(
        ui,
        look,
        &mut draft.kind,
        &[
            (Kind::Service, "Service"),
            (Kind::AnyApi, "Any API"),
            (Kind::Program, "Program"),
        ],
    );
    if draft.kind != before {
        page.command(Command::ForgetProviderTest);
    }
    ui.add_space(look.theme.spacing.normal);
    match draft.kind {
        Kind::Service => service_form(ui, page, &mut draft, &presets),
        Kind::AnyApi => any_api_form(ui, page, &mut draft),
        Kind::Program => program_form(ui, page, &mut draft),
    }
    set_scratch(ui, "keys.draft", draft);
}

fn service_form(
    ui: &mut Ui,
    page: &mut PageContext<'_>,
    draft: &mut Draft,
    presets: &[ProviderPreset],
) {
    let look = page.look;
    let chosen = presets.iter().find(|preset| preset.id == draft.preset);
    widgets::setting_row(
        ui,
        look,
        "Service",
        "Its address and API are filled in.",
        |ui| {
            ComboBox::from_id_salt("keys.preset")
                .selected_text(chosen.map_or("", |preset| preset.name.as_str()))
                .show_ui(ui, |ui| {
                    for preset in presets {
                        ui.selectable_value(&mut draft.preset, preset.id.clone(), &preset.name);
                    }
                })
        },
    );
    key_row(ui, page, draft, "Paste the key the service gave you.");
    let Some(preset) = chosen else {
        return;
    };
    let profile = ByokProfile {
        id: String::new(),
        name: preset.name.clone(),
        format: preset.format.clone(),
        base_url: preset.base_url.clone(),
        preset: preset.id.clone(),
        headers: BTreeMap::new(),
        models: Vec::new(),
    };
    ui.add_space(look.theme.spacing.tight);
    ui.horizontal_wrapped(|ui| {
        if !preset.key_page.is_empty()
            && widgets::pill_button(ui, look, "Get a key", Some("key"), Tone::Ghost).clicked()
        {
            if let Err(error) = dendri_desktop::launch::open(&preset.key_page) {
                *page.notice = Some(error.to_string());
            }
        }
        test_and_save(ui, page, draft, profile);
    });
    test_result(ui, page);
}

fn any_api_form(ui: &mut Ui, page: &mut PageContext<'_>, draft: &mut Draft) {
    let look = page.look;
    let formats = dendri_agent::api_formats();
    if draft.format.is_empty() {
        if let Some(first) = formats.first() {
            draft.format = first.id.to_owned();
        }
    }
    let selected = formats.iter().find(|format| format.id == draft.format);
    name_row(ui, page, draft, "My API");
    widgets::setting_row(ui, look, "API", "How it is spoken to.", |ui| {
        ComboBox::from_id_salt("keys.format")
            .selected_text(selected.map_or("", |format| format.label))
            .show_ui(ui, |ui| {
                for format in &formats {
                    ui.selectable_value(&mut draft.format, format.id.to_owned(), format.label);
                }
            })
    });
    let default_url = selected.map_or("", |format| format.default_base_url);
    widgets::setting_row(
        ui,
        look,
        "Address",
        "Where the API answers, such as a gateway or a server you run.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut draft.base_url)
                    .hint_text(default_url)
                    .desired_width(260.0),
            )
        },
    );
    key_row(ui, page, draft, "Leave empty if the API needs none.");
    widgets::setting_row(
        ui,
        look,
        "Extra headers",
        "One per line, written Name: value.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::multiline(&mut draft.headers)
                    .hint_text(t("X-Org-Id: my-team"))
                    .desired_rows(2)
                    .desired_width(260.0),
            )
        },
    );
    widgets::setting_row(
        ui,
        look,
        "Model names",
        "One per line. Leave empty to use the API's own list.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::multiline(&mut draft.models)
                    .desired_rows(2)
                    .desired_width(260.0),
            )
        },
    );
    let profile = ByokProfile {
        id: String::new(),
        name: draft.name.trim().to_owned(),
        format: draft.format.clone(),
        base_url: draft.base_url.trim().to_owned(),
        preset: String::new(),
        headers: parse_headers(&draft.headers),
        models: lines(&draft.models),
    };
    ui.add_space(look.theme.spacing.tight);
    ui.horizontal_wrapped(|ui| test_and_save(ui, page, draft, profile));
    test_result(ui, page);
}

fn program_form(ui: &mut Ui, page: &mut PageContext<'_>, draft: &mut Draft) {
    let look = page.look;
    name_row(ui, page, draft, "My program");
    widgets::setting_row(
        ui,
        look,
        "Program",
        "Its name on PATH, or its full path.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::singleline(&mut draft.program)
                    .hint_text(t("my-agent"))
                    .desired_width(260.0),
            )
        },
    );
    widgets::setting_row(
        ui,
        look,
        "Arguments",
        "One per line. {model} becomes the chosen model and {mcp_config} an MCP config with Dendri's tools. The request goes in on stdin.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::multiline(&mut draft.args)
                    .hint_text(t("--model\n{model}"))
                    .desired_rows(3)
                    .desired_width(260.0),
            )
        },
    );
    widgets::setting_row(
        ui,
        look,
        "Model names",
        "One per line, or fill in the arguments that list them.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::multiline(&mut draft.models)
                    .desired_rows(2)
                    .desired_width(260.0),
            )
        },
    );
    widgets::setting_row(
        ui,
        look,
        "Arguments that list models",
        "One per line; the program prints one model per line.",
        |ui| {
            widgets::text_field(
                ui,
                look,
                TextEdit::multiline(&mut draft.models_args)
                    .hint_text(t("models"))
                    .desired_rows(1)
                    .desired_width(260.0),
            )
        },
    );
    widgets::setting_row(ui, look, "Its reply", "How it writes its answer.", |ui| {
        widgets::segmented(
            ui,
            look,
            &mut draft.output,
            &[
                (OutputChoice::Text, "Plain text"),
                (OutputChoice::JsonLines, "JSON lines"),
            ],
        )
    });
    if draft.output == OutputChoice::JsonLines {
        widgets::setting_row(
            ui,
            look,
            "Text in each line",
            "A JSON pointer to the reply text, such as /item/text.",
            |ui| {
                widgets::text_field(
                    ui,
                    look,
                    TextEdit::singleline(&mut draft.text_pointer)
                        .hint_text(t("/text"))
                        .desired_width(260.0),
                )
            },
        );
    }
    let program = CustomCli {
        id: new_profile_id(),
        name: if draft.name.trim().is_empty() {
            draft.program.trim().to_owned()
        } else {
            draft.name.trim().to_owned()
        },
        program: draft.program.trim().to_owned(),
        args: lines(&draft.args),
        models: lines(&draft.models),
        models_args: lines(&draft.models_args),
        output: match draft.output {
            OutputChoice::Text => CliOutput::Text,
            OutputChoice::JsonLines => CliOutput::JsonLines {
                text_pointer: draft.text_pointer.trim().to_owned(),
            },
        },
    };
    let ready = !program.program.is_empty()
        && (!program.models.is_empty() || !program.models_args.is_empty())
        && match &program.output {
            CliOutput::Text => true,
            CliOutput::JsonLines { text_pointer } => text_pointer.starts_with('/'),
        };
    ui.add_space(look.theme.spacing.tight);
    widgets::caption(
        ui,
        look,
        "After saving, Settings > Models shows its models, or why it could not list them.",
    );
    let save = ui
        .add_enabled_ui(ready, |ui| {
            widgets::pill_button(ui, look, "Save program", Some("plus"), Tone::Accent)
        })
        .inner;
    if save.clicked() && ready {
        page.update::<AgentSettings>(|settings| settings.custom_clis.push(program));
        page.command(Command::RebuildProviders);
        *draft = Draft::default();
    }
}

fn name_row(ui: &mut Ui, page: &PageContext<'_>, draft: &mut Draft, hint: &str) {
    widgets::setting_row(ui, page.look, "Name", "Shown in the model picker.", |ui| {
        widgets::text_field(
            ui,
            page.look,
            TextEdit::singleline(&mut draft.name)
                .hint_text(hint)
                .desired_width(260.0),
        )
    });
}

fn key_row(ui: &mut Ui, page: &PageContext<'_>, draft: &mut Draft, detail: &str) {
    widgets::setting_row(ui, page.look, "Key", detail, |ui| {
        widgets::text_field(
            ui,
            page.look,
            TextEdit::singleline(&mut draft.key)
                .password(true)
                .desired_width(260.0),
        )
    });
}

/** Test and Save for a key profile. Test tries it without storing anything;
Save keeps the key in the credential store and the rest in settings. */
fn test_and_save(ui: &mut Ui, page: &mut PageContext<'_>, draft: &mut Draft, profile: ByokProfile) {
    let look = page.look;
    let needs_address = draft.kind == Kind::AnyApi && profile.base_url.is_empty();
    let needs_key = draft.kind == Kind::Service && draft.key.trim().is_empty();
    let ready = !needs_address && !needs_key;
    let testing = page.provider_test.is_some_and(|test| test.running);
    widgets::make_room(ui, look, "Test", "pulse");
    let test = ui
        .add_enabled_ui(ready && !testing, |ui| {
            widgets::pill_button(ui, look, "Test", Some("pulse"), Tone::Raised)
        })
        .inner;
    if test.clicked() && ready {
        page.command(Command::TestProvider(Box::new((
            profile.clone(),
            draft.key.trim().to_owned(),
        ))));
    }
    widgets::make_room(ui, look, "Save", "plus");
    let save = ui
        .add_enabled_ui(ready, |ui| {
            widgets::pill_button(ui, look, "Save", Some("plus"), Tone::Accent)
        })
        .inner;
    if !(save.clicked() && ready) {
        return;
    }
    let profile = ByokProfile {
        id: new_profile_id(),
        name: if profile.name.is_empty() {
            "My API".to_owned()
        } else {
            profile.name
        },
        ..profile
    };
    let key = draft.key.trim();
    if !key.is_empty() {
        if let Err(error) = keys::save(&profile.id, key) {
            *page.notice = Some(error.to_string());
            return;
        }
    }
    page.update::<AgentSettings>(|settings| settings.byok.push(profile));
    page.command(Command::RebuildProviders);
    page.command(Command::ForgetProviderTest);
    *draft = Draft {
        kind: draft.kind,
        ..Draft::default()
    };
}

/// What the last test found, or that it is still running.
fn test_result(ui: &mut Ui, page: &PageContext<'_>) {
    let look = page.look;
    let Some(test) = page.provider_test else {
        return;
    };
    ui.add_space(look.theme.spacing.tight);
    if test.running {
        widgets::working(ui, look, &[t("Trying it\u{2026}").to_owned()]);
        return;
    }
    match &test.result {
        Some(Ok(found)) => {
            ui.colored_label(color(look.theme.palette.success), found);
        }
        Some(Err(problem)) => {
            ui.colored_label(color(look.theme.palette.danger), problem);
        }
        None => {}
    }
}

/// `Name: value` lines as headers; lines without a name are skipped.
fn parse_headers(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

/// The non-blank lines of a text box, trimmed.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A unique id from the clock, which is enough for profiles made by hand.
fn new_profile_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{nanos:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_need_a_name_and_keep_colons_in_the_value() {
        let headers = parse_headers("X-Org: team\n: nameless\nnot a header\nAuth: a:b ");
        assert_eq!(headers.len(), 2);
        assert_eq!(headers["X-Org"], "team");
        assert_eq!(headers["Auth"], "a:b");
    }

    #[test]
    fn blank_lines_are_dropped() {
        assert_eq!(lines(" a \n\n b\n"), ["a", "b"]);
    }
}
