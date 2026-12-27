/*!
    Settings pages. Each page is one file under `pages/` that returns a `Page`
    from `register()`. Pages change settings through `PageContext` and ask for
    app-wide effects, such as re-registering shortcuts, with `Command`s, so a
    page never reaches into another part of the app.
*/

use std::sync::OnceLock;

use dendri_core::{AppPaths, SettingsSection, SettingsStore};
use egui::Ui;

use crate::look::Look;
use crate::state::ModelCatalog;
use crate::task::Task;

mod catalog {
    include!(concat!(env!("OUT_DIR"), "/pages.rs"));
}

/// An effect a page asks the app to carry out after the frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Ask every provider for its status and models again.
    RefreshModels,
    /// Rebuild providers from settings, then refresh, after paths or keys changed.
    RebuildProviders,
    /// Ask every provider that can say for its usage limits now.
    CheckUsage,
    /// Hand new control settings to the tool executor.
    ApplyControl,
    /// Register the shortcuts from settings again.
    ApplyHotkeys,
    /// Reload the theme file and motion preference.
    ReloadLook,
    /// Read a short line aloud in the chosen voice.
    SpeakSample,
    /// Hear the voice with this id without choosing it.
    HearVoice(String),
    /// Download the larger recognizer, or stop that download.
    DownloadHearing,
    CancelHearing,
    /// Delete the larger recognizer, so Dendri hears with the built-in one again.
    RemoveHearing,
    /// Runs a saved workflow, its blanks filled in.
    RunWorkflow(Box<Task>),
    /// Tries a key profile with this key, without saving either.
    TestProvider(Box<(dendri_agent::ByokProfile, String)>),
    /// Clears the last test's result, such as when the form changes.
    ForgetProviderTest,
    /// Opens Settings on the page with this id.
    OpenPage(&'static str),
    /// Opens the prompt bar.
    OpenPrompt,
    /// Opens the prompt bar with this in it, for the user to change and send.
    Draft(String),
    /// Shows the welcome again.
    ShowWelcome,
    Quit,
}

/// What a page can read and change.
pub struct PageContext<'a> {
    pub look: &'a Look,
    pub settings: &'a mut SettingsStore,
    pub catalog: &'a ModelCatalog,
    pub paths: &'a AppPaths,
    /// Problems with the global shortcuts, shown on the page that edits them.
    pub hotkey_problems: &'a [crate::hotkeys::HotkeyProblem],
    /// What Dendri has learned about the user.
    pub memory: &'a dendri_agent::Memory,
    /// The running conversation, which Start fresh clears.
    pub history: &'a dendri_agent::History,
    pub reminders: &'a dendri_agent::plans::Reminders,
    /// Every task Dendri worked on.
    pub activity: &'a crate::activity::Activity,
    /// The file the notes, the conversation and the history are in.
    pub saved: &'a crate::saved_data::SavedData,
    /// Lists the installed voices, which takes a moment.
    pub voices: fn() -> Vec<dendri_desktop::speaker::VoiceInfo>,
    /// The larger recognizer and its download.
    pub hearing: &'a crate::hearing_download::HearingDownload,
    /// Why CLI agents cannot reach Dendri's tools, if the bridge failed.
    pub bridge_error: Option<&'a str>,
    /// The last test of a provider from Settings > Providers, if there was one.
    pub provider_test: Option<&'a crate::state::ProviderTest>,
    pub commands: &'a mut Vec<Command>,
    /// A message for the user, shown at the bottom of the settings window.
    pub notice: &'a mut Option<String>,
}

impl PageContext<'_> {
    /// Reads a settings section.
    pub fn get<S: SettingsSection>(&self) -> S {
        self.settings.get()
    }

    /// Changes a settings section; the app writes the file shortly after.
    pub fn update<S: SettingsSection>(&mut self, change: impl FnOnce(&mut S)) {
        if let Err(error) = self.settings.update(change) {
            *self.notice = Some(error.to_string());
        }
    }

    pub fn command(&mut self, command: Command) {
        if !self.commands.contains(&command) {
            self.commands.push(command);
        }
    }
}

/// One page in the settings window's navigation.
pub struct Page {
    pub id: &'static str,
    pub title: &'static str,
    /// Icon id from the icon catalog.
    pub icon: &'static str,
    /// Position in the navigation, lowest first.
    pub order: u16,
    pub show: fn(&mut Ui, &mut PageContext<'_>),
}

/// Every page, in navigation order.
pub fn all() -> &'static [Page] {
    static PAGES: OnceLock<Vec<Page>> = OnceLock::new();
    PAGES.get_or_init(|| {
        let mut pages = catalog::all();
        pages.sort_by_key(|page| (page.order, page.id));
        pages
    })
}

/** A card whose heading folds it open or shut, remembering how the user left
it. `key` names it in the settings file; `open_at_first` is how it starts
until the user changes it. */
pub fn fold_card<R>(
    ui: &mut Ui,
    page: &mut PageContext<'_>,
    key: &str,
    title: &str,
    detail: &str,
    open_at_first: bool,
    body: impl FnOnce(&mut Ui, &mut PageContext<'_>) -> R,
) -> Option<R> {
    let look = page.look;
    let open = page
        .get::<crate::ui_settings::UiSettings>()
        .folds
        .get(key)
        .copied()
        .unwrap_or(open_at_first);
    let (flip, inner) = crate::widgets::card(ui, look, |ui| {
        crate::widgets::fold(
            ui,
            look,
            crate::widgets::FoldHeading {
                key,
                kind: crate::widgets::FoldKind::Section,
                title: title.into(),
                detail: detail.into(),
                open,
            },
            |_| {},
            |ui| body(ui, page),
        )
    })
    .inner;
    if flip {
        page.update::<crate::ui_settings::UiSettings>(|settings| {
            settings.folds.insert(key.to_owned(), !open);
        });
    }
    inner
}

/// Per-page scratch state, such as a half-filled form, kept in egui's memory.
pub fn scratch<T: Clone + Default + Send + Sync + 'static>(ui: &Ui, key: &str) -> T {
    ui.data(|data| {
        data.get_temp::<T>(egui::Id::unique(("page-scratch", key)))
            .unwrap_or_default()
    })
}

pub fn set_scratch<T: Clone + Send + Sync + 'static>(ui: &Ui, key: &str, value: T) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique(("page-scratch", key)), value));
}

/** A box to search a list with. What is typed is kept under `key` between
frames, and returned. */
pub fn search_field(ui: &mut Ui, look: &Look, key: &str, hint: &str) -> String {
    let mut typed: String = scratch(ui, key);
    let width = ui.available_width();
    let edit = egui::TextEdit::singleline(&mut typed)
        .hint_text(dendri_core::i18n::t(hint))
        .desired_width(width);
    if crate::widgets::text_field(ui, look, edit).changed() {
        set_scratch(ui, key, typed.clone());
    }
    typed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_ids_are_unique_and_icons_exist() {
        let pages = all();
        assert!(!pages.is_empty());
        let mut ids: Vec<&str> = pages.iter().map(|page| page.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), pages.len());
        for page in pages {
            assert!(
                crate::icon::exists(page.icon),
                "page {} uses unknown icon {}",
                page.id,
                page.icon
            );
        }
    }
}
