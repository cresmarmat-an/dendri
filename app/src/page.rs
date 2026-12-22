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
    /// Download the larger recognizer, or stop that download.
    DownloadHearing,
    CancelHearing,
    /// Delete the larger recognizer, so Dendri hears with the built-in one again.
    RemoveHearing,
    /// Sends a saved workflow's request, its blanks filled in.
    RunWorkflow(String),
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
    /// The larger recognizer and its download.
    pub hearing: &'a crate::hearing_download::HearingDownload,
    /// Why CLI agents cannot reach Dendri's tools, if the bridge failed.
    pub bridge_error: Option<&'a str>,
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
