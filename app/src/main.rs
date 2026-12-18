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
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Context as _;
use dendri_core::{AppPaths, SettingsStore, Theme};
use tracing_subscriber::EnvFilter;

use crate::app::{DendriApp, Startup};
use crate::dock::Dock;
use crate::ui_settings::{RendererChoice, UiSettings};

const LOG_FILE: &str = "dendri.log";
const WINDOW_TITLE: &str = "Dendri";
const FAILURE_TITLE: &str = "Dendri could not keep running";
/// Per user session, so two people signed in to one PC each get their own Dendri.
const SINGLE_INSTANCE_LOCK: &str = "Local\\Dendri.SingleInstance";
const DEFAULT_LOG_FILTER: &str = "info,wgpu=warn,naga=warn,eframe=warn";

/// Where this run writes its log, once the file is open.
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
/// Only the first crash gets a message box; a second one while it shows would bury it.
static CRASH_SHOWN: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    install_crash_report();
    match run() {
        Ok(()) => {
            tracing::info!("Dendri closed");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!("Dendri could not start: {error:#}");
            tell_user(&format!("Dendri could not start.\n\n{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let paths = AppPaths::resolve().context("could not find the app data folders")?;
    paths
        .ensure()
        .context("could not create the app data folders")?;
    start_logging(&paths);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        os = std::env::consts::OS,
        "Dendri starting"
    );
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
    tracing::info!(
        renderer = ?ui_settings.renderer,
        position = ?options.viewport.position,
        size = ?options.viewport.inner_size,
        "opening the window"
    );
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
            tracing::info!("window is up");
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("the window could not start: {error}"))
}

/** Logs any panic with where it happened, then tells the user, so a crash is
never silent. Runs before the process unwinds or aborts, which also covers a
panic inside a window procedure that Windows calls directly. */
fn install_crash_report() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload_as_str().unwrap_or("no message");
        let location = info
            .location()
            .map_or_else(|| "an unknown place".to_owned(), ToString::to_string);
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("unnamed");
        tracing::error!(thread, %location, "Dendri crashed: {message}");
        if !CRASH_SHOWN.swap(true, Ordering::SeqCst) {
            tell_user(&format!(
                "Dendri ran into a bug and has to stop.\n\n{message}\n(thread {thread}, {location})"
            ));
        }
        default_hook(info);
    }));
}

/// Shows a failure in a message box, naming the log file when there is one.
fn tell_user(details: &str) {
    let text = match LOG_PATH.get() {
        Some(path) => format!("{details}\n\nThe log is at:\n{}", path.display()),
        None => details.to_owned(),
    };
    dendri_desktop::show_error(FAILURE_TITLE, &text);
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
    let log_path = log_dir.join(LOG_FILE);
    let opened = std::fs::create_dir_all(&log_dir).and_then(|()| File::create(&log_path));
    let result = match opened {
        Ok(file) => {
            // Logging starts once per process, so this is the only write.
            let _ = LOG_PATH.set(log_path);
            builder.with_writer(Mutex::new(file)).try_init()
        }
        Err(error) => {
            eprintln!("Dendri could not open its log file: {error}");
            builder.try_init()
        }
    };
    if let Err(error) = result {
        eprintln!("Dendri could not start logging: {error}");
    }
}
