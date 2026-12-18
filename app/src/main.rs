#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/*!
    Dendri: a desktop AI companion. The Dendri mascot waits at the screen edge;
    click it or press the summon shortcut, say what you want, and the chosen
    model works on your computer through Dendri's tools.
*/

mod app;
mod dock;
mod events;
mod feed;
mod hotkeys;
mod icon;
mod look;
mod page;
mod paint;
mod picker;
mod pointer_layer;
mod prompt_bar;
mod services;
mod settings_window;
mod state;
mod ui_settings;
mod voice;
mod widgets;

use std::fs::File;
use std::sync::Mutex;

use anyhow::Context as _;
use dendri_core::{AppPaths, SettingsStore, Theme};
use tracing_subscriber::EnvFilter;

use crate::app::{DendriApp, Startup};
use crate::dock::Dock;
use crate::ui_settings::{RendererChoice, UiSettings};

const LOG_FILE: &str = "dendri.log";
const WINDOW_TITLE: &str = "Dendri";
/// Per user session, so two people signed in to one PC each get their own Dendri.
const SINGLE_INSTANCE_LOCK: &str = "Local\\Dendri.SingleInstance";
const DEFAULT_LOG_FILTER: &str = "info,wgpu=warn,naga=warn,eframe=warn";

fn main() -> anyhow::Result<()> {
    let paths = AppPaths::resolve().context("could not find the app data folders")?;
    paths
        .ensure()
        .context("could not create the app data folders")?;
    start_logging(&paths);
    let _instance = match dendri_desktop::claim_single_instance(SINGLE_INSTANCE_LOCK, WINDOW_TITLE)
    {
        dendri_desktop::Instance::First(guard) => guard,
        dendri_desktop::Instance::AlreadyRunning => {
            tracing::info!("Dendri is already running; brought it forward and quit");
            return Ok(());
        }
    };

    let settings =
        SettingsStore::load(&paths.settings_file()).context("could not read settings")?;
    let theme = Theme::load(&paths.theme_file()).unwrap_or_else(|error| {
        tracing::warn!(%error, "theme file has a problem; using the built-in look");
        Theme::built_in()
    });
    let ui_settings: UiSettings = settings.get();
    let options = native_options(&ui_settings);
    let startup = Startup {
        paths,
        settings,
        theme,
    };

    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |creation| {
            let app = DendriApp::new(&creation.egui_ctx, startup)?;
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("the window could not start: {error}"))
}

/// Dendri's window is the root viewport: small, frameless, see-through and above other windows.
fn native_options(ui_settings: &UiSettings) -> eframe::NativeOptions {
    let size = ui_settings.dock_window();
    let viewport = egui::ViewportBuilder::default()
        .with_title(WINDOW_TITLE)
        .with_icon(settings_window::window_icon())
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_inner_size([size, size])
        .with_position(Dock::initial_position(ui_settings));
    let renderer = match ui_settings.renderer {
        RendererChoice::Glow => eframe::Renderer::Glow,
        RendererChoice::Wgpu => eframe::Renderer::Wgpu,
    };
    eframe::NativeOptions {
        viewport,
        renderer,
        persist_window: false,
        ..Default::default()
    }
}

/// Logs go to a file because release builds have no console. `DENDRI_LOG` overrides the filter.
fn start_logging(paths: &AppPaths) {
    let filter = EnvFilter::try_from_env("DENDRI_LOG")
        .unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    let log_dir = paths.log_dir();
    let opened =
        std::fs::create_dir_all(&log_dir).and_then(|()| File::create(log_dir.join(LOG_FILE)));
    let result = match opened {
        Ok(file) => builder.with_writer(Mutex::new(file)).try_init(),
        Err(error) => {
            eprintln!("Dendri could not open its log file: {error}");
            builder.try_init()
        }
    };
    if let Err(error) = result {
        eprintln!("Dendri could not start logging: {error}");
    }
}
