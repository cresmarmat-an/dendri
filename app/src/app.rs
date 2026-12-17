/*!
    The app: owns settings, background services and the three windows (Ion's
    dock, the prompt bar and settings), routes background events to them and
    turns user actions into runs.
*/

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use axon_agent::{AgentSettings, ControlSettings};
use axon_core::{AppPaths, SettingsStore, Theme};
use egui::{ViewportCommand, ViewportId};

use crate::dock::{Dock, DockAction, DockView, Moved};
use crate::events::{Notifier, UiEvent};
use crate::hotkeys::{HotkeyAction, Hotkeys};
use crate::look::Look;
use crate::page::Command;
use crate::picker::Choice;
use crate::prompt_bar::{PromptAction, PromptBar, PromptView};
use crate::services::{RunSpec, Services};
use crate::settings_window::{SettingsView, SettingsWindow};
use crate::state::{Conversation, ModelCatalog};
use crate::ui_settings::UiSettings;

/// Settings are written at most this often while they change.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// How often new windows are re-checked for capture exclusion.
const SHIELD_INTERVAL: Duration = Duration::from_secs(1);

pub struct AxonApp {
    paths: AppPaths,
    settings: SettingsStore,
    ui_settings: UiSettings,
    agent: AgentSettings,
    control: ControlSettings,
    look: Look,
    services: Services,
    catalog: ModelCatalog,
    conversation: Conversation,
    events: Receiver<UiEvent>,
    hotkeys: Hotkeys,
    dock: Dock,
    prompt: PromptBar,
    settings_window: SettingsWindow,
    commands: Vec<Command>,
    changed_at: Option<Instant>,
    last_shield: Option<Instant>,
}

/// What the app needs to start, gathered before the window exists.
pub struct Startup {
    pub paths: AppPaths,
    pub settings: SettingsStore,
    pub theme: Theme,
}

impl AxonApp {
    pub fn new(ctx: &egui::Context, startup: Startup) -> anyhow::Result<Self> {
        let Startup {
            paths,
            settings,
            theme,
        } = startup;
        let ui_settings: UiSettings = settings.get();
        let agent: AgentSettings = settings.get();
        let control: ControlSettings = settings.get();
        let look = Look::new(theme, ui_settings.reduce_motion);
        look.apply(ctx);

        let (notifier, events) = Notifier::new(ctx.clone());
        let mut hotkeys = Hotkeys::new(notifier.clone());
        hotkeys.apply(&shortcuts(&ui_settings));
        let services = Services::start(paths.clone(), agent.clone(), control.clone(), notifier)?;
        let dock = Dock::new(&ui_settings);
        let mut app = Self {
            paths,
            settings,
            ui_settings,
            agent,
            control,
            look,
            services,
            catalog: ModelCatalog::default(),
            conversation: Conversation::default(),
            events,
            hotkeys,
            dock,
            prompt: PromptBar::default(),
            settings_window: SettingsWindow::default(),
            commands: Vec::new(),
            changed_at: None,
            last_shield: None,
        };
        app.refresh_models();
        Ok(app)
    }

    fn refresh_models(&mut self) {
        self.services.refresh();
        let generation = self.services.generation();
        let providers = self
            .services
            .providers()
            .iter()
            .map(|provider| (provider.id(), provider.name()));
        self.catalog.reset(generation, providers);
    }

    /// Re-reads the cached sections after the settings window changed them.
    fn reload_sections(&mut self) {
        self.ui_settings = self.settings.get();
        self.agent = self.settings.get();
        self.control = self.settings.get();
        if self.look.reduce_motion != self.ui_settings.reduce_motion {
            self.look.reduce_motion = self.ui_settings.reduce_motion;
        }
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: UiEvent) {
        match event {
            UiEvent::Status {
                generation,
                provider,
                status,
            } => self.catalog.set_status(generation, &provider, status),
            UiEvent::Models {
                generation,
                provider,
                result,
            } => self.catalog.set_models(generation, &provider, result),
            UiEvent::Run(run_event) => self.conversation.apply(run_event),
            UiEvent::RunFinished(result) => self.conversation.finish(result),
            UiEvent::Approval { request, reply } => {
                self.conversation.ask(request, reply);
                self.prompt.show_bar();
                self.dock.wake();
                ctx.send_viewport_cmd_to(
                    PromptBar::id(),
                    ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational),
                );
            }
            UiEvent::Hotkey(id) => match self.hotkeys.action(id) {
                Some(HotkeyAction::Summon) => {
                    self.prompt.toggle();
                    self.dock.wake();
                }
                Some(HotkeyAction::Stop) => self.conversation.stop(),
                None => {}
            },
        }
    }

    fn run_commands(&mut self, ctx: &egui::Context) {
        for command in std::mem::take(&mut self.commands) {
            match command {
                Command::RefreshModels => self.refresh_models(),
                Command::RebuildProviders => {
                    self.services.rebuild(self.agent.clone());
                    self.refresh_models();
                }
                Command::ApplyControl => self.services.set_control(self.control.clone()),
                Command::ApplyHotkeys => self.hotkeys.apply(&shortcuts(&self.ui_settings)),
                Command::ReloadLook => self.reload_look(ctx),
                Command::Quit => {
                    self.save_now();
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
    }

    fn reload_look(&mut self, ctx: &egui::Context) {
        match Theme::load(&self.paths.theme_file()) {
            Ok(theme) => self.look.theme = theme,
            Err(error) => {
                tracing::warn!(%error, "theme file has a problem; keeping the current look");
                self.conversation.error = Some(format!("Theme file not loaded: {error}"));
            }
        }
        self.look.reduce_motion = self.ui_settings.reduce_motion;
        self.look.apply(ctx);
    }

    fn send(&mut self) {
        let prompt = self.conversation.draft.trim().to_owned();
        if prompt.is_empty() || self.conversation.is_running() {
            return;
        }
        if self.agent.provider.is_empty() || self.agent.model.is_empty() {
            self.conversation.error = Some("Pick a model first.".into());
            return;
        }
        let spec = RunSpec {
            provider: self.agent.provider.clone(),
            model: self.agent.model.clone(),
            prompt,
            mode: self.control.mode,
        };
        match self.services.run(spec) {
            Ok(cancel) => {
                self.conversation.begin(cancel);
                self.conversation.draft.clear();
            }
            Err(error) => self.conversation.error = Some(error),
        }
    }

    fn choose(&mut self, choice: Choice) {
        let Choice { provider, model } = choice;
        self.update_settings(|agent: &mut AgentSettings| {
            agent.provider = provider;
            agent.model = model;
        });
        self.agent = self.settings.get();
        self.conversation.error = None;
    }

    fn update_settings<S: axon_core::SettingsSection>(&mut self, change: impl FnOnce(&mut S)) {
        if let Err(error) = self.settings.update(change) {
            tracing::error!(%error, "could not store a setting");
        }
    }

    fn remember_dock(&mut self, moved: Moved) {
        let screen = self.dock.screen();
        self.update_settings(|ui: &mut UiSettings| {
            ui.dock_side = moved.side;
            ui.dock_y = moved.y;
            ui.last_screen = [screen.x, screen.y];
        });
        self.ui_settings = self.settings.get();
    }

    fn save_soon(&mut self) {
        if !self.settings.is_dirty() {
            return;
        }
        let since = *self.changed_at.get_or_insert_with(Instant::now);
        if since.elapsed() >= SAVE_DELAY {
            self.save_now();
        }
    }

    fn save_now(&mut self) {
        self.changed_at = None;
        if !self.settings.is_dirty() {
            return;
        }
        if let Err(error) = self.settings.save() {
            tracing::error!(%error, "could not save settings");
        }
    }

    /// Marks every Axon window as hidden from screen capture, including ones opened since the last pass.
    fn shield(&mut self, force: bool) {
        let due = self
            .last_shield
            .is_none_or(|last| last.elapsed() >= SHIELD_INTERVAL);
        if force || due {
            axon_desktop::exclude_own_windows_from_capture();
            self.last_shield = Some(Instant::now());
        }
    }

    fn handle_prompt(&mut self, actions: Vec<PromptAction>) {
        for action in actions {
            match action {
                PromptAction::Send => self.send(),
                PromptAction::Stop => self.conversation.stop(),
                PromptAction::OpenSettings => self.settings_window.show_window(),
                PromptAction::Close => self.prompt.close(),
                PromptAction::Choose(choice) => self.choose(choice),
                PromptAction::Answer(allowed) => {
                    if let Some(approval) = self.conversation.approval.take() {
                        approval.answer(allowed);
                    }
                }
            }
        }
    }
}

impl eframe::App for AxonApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(ctx, event);
        }
        self.run_commands(ctx);
        self.save_soon();
        self.shield(false);
        if self.settings.is_dirty() {
            ctx.request_repaint_after(SAVE_DELAY);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let was_open = (self.prompt.open, self.settings_window.open);

        let view = DockView {
            look: &self.look,
            settings: &self.ui_settings,
            conversation: &self.conversation,
            prompt_open: self.prompt.open,
            mode: self.control.mode,
        };
        let (action, moved) = self.dock.show(ui, &view);
        match action {
            Some(DockAction::TogglePrompt) => self.prompt.toggle(),
            Some(DockAction::OpenSettings) => self.settings_window.show_window(),
            None => {}
        }
        if let Some(moved) = moved {
            self.remember_dock(moved);
        }

        let prompt_view = PromptView {
            look: &self.look,
            conversation: &mut self.conversation,
            catalog: &self.catalog,
            agent: &self.agent,
            mode: self.control.mode,
            stop_hotkey: &self.ui_settings.stop_hotkey,
            anchor: self.dock.window_rect(&self.ui_settings),
            side: self.ui_settings.dock_side,
            screen: self.dock.screen(),
            width: self.ui_settings.prompt_width,
        };
        let actions = self.prompt.show(&ctx, prompt_view);
        self.handle_prompt(actions);

        if self.settings_window.open {
            let settings_view = SettingsView {
                look: &self.look,
                settings: &mut self.settings,
                catalog: &self.catalog,
                paths: &self.paths,
                hotkey_problems: &self.hotkeys.problems,
                bridge_error: self.services.bridge_error.as_deref(),
                commands: &mut self.commands,
                screen: self.dock.screen(),
            };
            self.settings_window.show(&ctx, settings_view);
            if self.settings.is_dirty() {
                self.reload_sections();
            }
        }

        let now_open = (self.prompt.open, self.settings_window.open);
        if now_open != was_open {
            // A window that opened this frame needs its capture exclusion as soon as it exists.
            ctx.request_repaint();
            self.shield(true);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl Drop for AxonApp {
    fn drop(&mut self) {
        self.conversation.stop();
        self.save_now();
    }
}

fn shortcuts(settings: &UiSettings) -> [(&str, HotkeyAction); 2] {
    [
        (settings.summon_hotkey.as_str(), HotkeyAction::Summon),
        (settings.stop_hotkey.as_str(), HotkeyAction::Stop),
    ]
}
