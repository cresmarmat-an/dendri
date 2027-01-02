#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/*!
    Dendri: a desktop AI companion. The Dendri mascot waits at the screen edge;
    click it or press the summon shortcut, say what you want, and the chosen
    model works on your computer through Dendri's tools.
*/

mod activity;
mod agenda;
mod alerts;
mod app;
mod attachments;
mod checkup;
mod click_through;
mod dock;
mod drawing_layer;
mod edge_mask;
mod emerge;
mod events;
mod feed;
mod fonts;
mod goo;
mod hearing_download;
mod hotkeys;
mod icon;
mod look;
mod narrator;
mod overlay;
mod pace;
mod page;
#[cfg(test)]
mod page_stage;
mod paint;
mod panel;
mod picker;
mod pointer_layer;
mod prompt_bar;
mod report;
mod saved_data;
mod services;
mod settings_search;
mod settings_window;
mod shared_rows;
mod sketch;
#[cfg(test)]
mod software_render;
mod start_guard;
mod state;
mod task;
mod ui_settings;
mod unfold;
mod usage;
mod voice;
mod voice_list;
mod welcome;
mod widgets;
mod workflows;

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use dendri_agent::{ControlMode, ControlSettings};
use dendri_core::{AppPaths, SettingsStore, Theme};
use tracing_subscriber::EnvFilter;

use crate::app::{DendriApp, Startup};
use crate::dock::Dock;
use crate::look::Look;
use crate::start_guard::{Pick, StartGuard};
use crate::ui_settings::{RendererChoice, Setup, UiSettings};

/// This start's log, in the log folder.
const LOG_FILE: &str = "dendri.log";
/// The session before this one, kept when Dendri starts.
const PREVIOUS_LOG_FILE: &str = "dendri.previous.log";
const WINDOW_TITLE: &str = "Dendri";
const FAILURE_TITLE: &str = "Dendri could not keep running";
/// Per user session, so two people signed in to one PC each get their own Dendri.
const SINGLE_INSTANCE_LOCK: &str = "Local\\Dendri.SingleInstance";
const DEFAULT_LOG_FILTER: &str = "info,wgpu=warn,naga=warn,eframe=warn";
/** Forces a renderer (`glow` or `wgpu`) for one run. Dendri sets it itself when
it starts again with the other renderer, and a forced run never falls back. */
const RENDERER_ENV: &str = "DENDRI_RENDERER";

/// Where this run writes its log, once the file is open.
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
/// Only the first crash gets a message box; a second one while it shows would bury it.
static CRASH_SHOWN: AtomicBool = AtomicBool::new(false);
/// Set once the renderer works and the app is built, so a later error is not blamed on the renderer.
static WINDOW_UP: AtomicBool = AtomicBool::new(false);

/// How a run ended without an error.
enum Ended {
    Closed,
    /// The renderer could not start on this PC; start again with this one.
    Retry(RendererChoice),
}

/// Longest Dendri waits at exit for speaking or hearing work that is in flight.
const VOICE_CLOSE_WAIT: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    let started = Instant::now();
    install_crash_report();
    let ended = run(started);
    /* Speaking and hearing run on their own threads; let any model work in
    flight finish so the process does not end underneath it. */
    if !dendri_voice::close(VOICE_CLOSE_WAIT) {
        tracing::warn!("Dendri's voice was still busy when Dendri closed");
    }
    let outcome = ended.and_then(|ended| match ended {
        Ended::Closed => {
            tracing::info!("Dendri closed");
            Ok(())
        }
        Ended::Retry(renderer) => relaunch(renderer),
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("Dendri could not start: {error:#}");
            tell_user(&format!("Dendri could not start.\n\n{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run(started: Instant) -> anyhow::Result<Ended> {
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
            return Ok(Ended::Closed);
        }
    };

    let new_install = is_new_install(&paths);
    let (mut settings, broken) = SettingsStore::load_or_recover(&paths.settings_file())
        .context("could not read settings")?;
    if let Some(kept) = broken {
        tracing::warn!(
            kept = %kept.display(),
            "the settings file was damaged; it was set aside and Dendri started with defaults"
        );
    }
    if new_install {
        tracing::info!("first start on this computer; the welcome will show");
        start_new_install(&mut settings).context("could not store the first settings")?;
    }
    let mut ui_settings: UiSettings = settings.get();
    dendri_core::i18n::choose(&ui_settings.language);
    // Windows' own choice is known once there is a window; the app follows it then.
    let shade = ui_settings.look.shade(None);
    let theme =
        Theme::load(shade, &paths.theme_file(), &paths.dark_theme_file()).unwrap_or_else(|error| {
            tracing::warn!(%error, "a theme file has a problem; using the built-in look");
            Theme::built_in(shade)
        });
    let died = StartGuard::died(paths.data_dir());
    let pick = start_guard::pick(ui_settings.renderer, forced_renderer(), &died);
    let renderer = match pick {
        Pick::Forced(renderer) | Pick::Saved(renderer) => renderer,
        Pick::Switched { from, to } => {
            tracing::warn!(
                failed = from.name(),
                next = to.name(),
                "the last start crashed before the renderer drew anything"
            );
            to
        }
        Pick::BothFailed => {
            StartGuard::clear(paths.data_dir());
            anyhow::bail!(
                "Dendri's graphics crashed while starting with both Direct3D 12 and OpenGL. \
                 A newer graphics driver from your PC maker or GPU vendor usually fixes this. \
                 Dendri will try both again on the next start."
            );
        }
    };
    ui_settings.renderer = renderer;
    // Only the saved renderer falls back in this process; a forced or switched one already did.
    let may_fall_back = matches!(pick, Pick::Saved(_));
    let start_guard = StartGuard::arm(paths.data_dir(), renderer, &died);
    let options = native_options(&ui_settings);
    tracing::info!(
        renderer = ?ui_settings.renderer,
        position = ?options.viewport.position,
        size = ?options.viewport.inner_size,
        "opening the window"
    );
    let mut startup = Startup {
        paths,
        settings,
        look: Look::new(theme, shade, ui_settings.reduce_motion),
        started,
        start_guard,
    };

    let result = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |creation| {
            // eframe builds the renderer before the app, so reaching here means it works.
            log_graphics(creation);
            if !may_fall_back {
                remember_renderer(&mut startup.settings, renderer);
            }
            let app = DendriApp::new(&creation.egui_ctx, startup)?;
            WINDOW_UP.store(true, Ordering::SeqCst);
            tracing::info!(elapsed_ms = started.elapsed().as_millis(), "window is up");
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) => Ok(Ended::Closed),
        Err(error) if may_fall_back && !WINDOW_UP.load(Ordering::SeqCst) => {
            tracing::warn!(
                failed = renderer.name(),
                next = renderer.other().name(),
                "the renderer could not start: {error}"
            );
            Ok(Ended::Retry(renderer.other()))
        }
        Err(error) => Err(anyhow::anyhow!(
            "the window could not start with the {} renderer: {error}",
            renderer.name()
        )),
    }
}

/** Whether nobody has used Dendri here before. Any file an earlier version
left counts as use, so an update never shows the welcome or changes how
Dendri behaves. */
fn is_new_install(paths: &AppPaths) -> bool {
    ![
        paths.settings_file(),
        paths.models_cache_file(),
        paths.archive_file(),
        paths.earlier_conversation_file(),
        paths.earlier_memory_file(),
    ]
    .iter()
    .any(|file| file.exists())
}

/** A new user sees the welcome, and until they choose otherwise there Dendri
asks before it acts. */
fn start_new_install(settings: &mut SettingsStore) -> Result<(), dendri_core::SettingsError> {
    settings.update::<UiSettings>(|ui| ui.setup = Setup::Pending)?;
    settings.update::<ControlSettings>(|control| control.mode = ControlMode::Ask)?;
    settings.save()
}

/// The renderer `DENDRI_RENDERER` asks for, if it names one.
fn forced_renderer() -> Option<RendererChoice> {
    let value = std::env::var(RENDERER_ENV).ok()?;
    let renderer = RendererChoice::from_name(&value);
    if renderer.is_none() {
        tracing::warn!("{RENDERER_ENV}={value} is not a renderer; using the setting");
    }
    renderer
}

/// Logs the GPU, driver and graphics API the renderer is using.
fn log_graphics(creation: &eframe::CreationContext<'_>) {
    if let Some(state) = &creation.wgpu_render_state {
        let info = state.adapter.get_info();
        tracing::info!(
            backend = ?info.backend,
            adapter = %info.name,
            driver = %info.driver,
            driver_info = %info.driver_info,
            "graphics adapter"
        );
    }
    if let Some(gl) = &creation.gl {
        use eframe::glow::HasContext as _;
        // SAFETY: plain string queries on the context eframe just made current.
        let (adapter, version) = unsafe {
            (
                gl.get_parameter_string(eframe::glow::RENDERER),
                gl.get_parameter_string(eframe::glow::VERSION),
            )
        };
        tracing::info!(backend = "OpenGL", %adapter, %version, "graphics adapter");
    }
}

/// Keeps a renderer that just worked, so the next start goes straight to it.
fn remember_renderer(settings: &mut SettingsStore, renderer: RendererChoice) {
    let saved = settings
        .update::<UiSettings>(|ui| ui.renderer = renderer)
        .and_then(|()| settings.save());
    match saved {
        Ok(()) => tracing::info!(renderer = renderer.name(), "renderer saved for next time"),
        Err(error) => tracing::warn!(%error, "could not save the renderer that worked"),
    }
}

/** Starts Dendri again with `renderer`. A process can open only one event loop,
so the other renderer needs a fresh process. This one has already let go of the
single-instance lock, so the new one starts normally. */
fn relaunch(renderer: RendererChoice) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("could not find dendri.exe to start it again")?;
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(RENDERER_ENV, renderer.name())
        .spawn()
        .with_context(|| {
            format!(
                "could not start Dendri again with the {} renderer",
                renderer.name()
            )
        })?;
    tracing::info!(
        renderer = renderer.name(),
        "started again with the other renderer"
    );
    Ok(())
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
        wgpu_options: see_through_wgpu(),
        ..Default::default()
    }
}

/**
    The wgpu setup for see-through windows. A DX12 swapchain made from the
    window itself is always opaque, so on Windows wgpu presents through a
    DirectComposition visual, which keeps each pixel's alpha.
    `WGPU_DX12_PRESENTATION_SYSTEM` still overrides it.

    On Windows wgpu uses Direct3D 12 alone. Only Direct3D 12 can present
    through DirectComposition, so Vulkan there would mean an opaque window,
    and some Intel Vulkan drivers crash inside their own code while wgpu
    lists adapters. `WGPU_BACKEND` still overrides the choice.
*/
fn see_through_wgpu() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    if cfg!(windows) {
        setup.instance_descriptor.backends =
            eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
    }
    setup
        .instance_descriptor
        .backend_options
        .dx12
        .presentation_system = eframe::wgpu::Dx12SwapchainKind::DxgiFromVisual.with_env();
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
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
    // A forced run is usually the relaunch, which keeps the first attempt's lines.
    let append = std::env::var_os(RENDERER_ENV).is_some();
    if !append {
        /* The last session's log is kept beside the new one, so a problem is
        still there to read after Dendri is started again. */
        let _ = std::fs::rename(&log_path, log_dir.join(PREVIOUS_LOG_FILE));
    }
    let opened = std::fs::create_dir_all(&log_dir).and_then(|()| {
        OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&log_path)
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_install_gets_the_welcome_and_asks_first() {
        let folder = std::env::temp_dir().join(format!("dendri-first-{}", std::process::id()));
        let paths = AppPaths::at(&folder.join("config"), &folder.join("data"));
        paths.ensure().expect("the folders are made");
        assert!(is_new_install(&paths));
        let mut settings = SettingsStore::load(&paths.settings_file()).expect("settings start");
        start_new_install(&mut settings).expect("the first settings are stored");
        assert_eq!(settings.get::<UiSettings>().setup, Setup::Pending);
        assert_eq!(settings.get::<ControlSettings>().mode, ControlMode::Ask);
        assert!(!is_new_install(&paths));

        // Someone who used an earlier version keeps what they had.
        std::fs::remove_file(paths.settings_file()).expect("the settings are removed");
        std::fs::write(paths.models_cache_file(), "{}").expect("a model list is left");
        assert!(!is_new_install(&paths));
        let kept = SettingsStore::load(&paths.settings_file()).expect("settings start");
        assert_eq!(kept.get::<UiSettings>().setup, Setup::Done);
        assert_eq!(kept.get::<ControlSettings>().mode, ControlMode::Autonomous);
        std::fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    #[cfg(windows)]
    #[test]
    fn wgpu_on_windows_uses_direct3d_12_alone() {
        if std::env::var_os("WGPU_BACKEND").is_some() {
            return;
        }
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = see_through_wgpu().wgpu_setup else {
            panic!("Dendri makes its own wgpu instance");
        };
        assert_eq!(
            setup.instance_descriptor.backends,
            eframe::wgpu::Backends::DX12
        );
    }
}
