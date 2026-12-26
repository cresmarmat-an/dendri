/*!
    The settings window: a frameless panel over the sky gradient, a
    left column with a search box, every page from the page catalog and Quit,
    and the chosen page or the search results on the right. Pages are found by
    the build step, so adding one is adding one file under src/pages, and its
    settings are searchable without listing them anywhere else.
*/

use dendri_core::{AppPaths, SettingsStore};
use dendri_mascot::{Mood, Point, Pose};
use egui::{
    Align, Layout, Pos2, Rect, RichText, Sense, Ui, UiBuilder, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId,
};

use crate::icon::{self, IconFrame};
use crate::look::{color, Look};
use crate::page::{self, Command, PageContext};
use crate::paint::{self, Raised};
use crate::settings_search::{self, Entry};
use crate::state::ModelCatalog;
use crate::widgets::{self, Tone};

const SIZE: Vec2 = Vec2::new(880.0, 600.0);
/// The least the window shrinks to on a small or highly scaled screen.
const MIN_SIZE: Vec2 = Vec2::new(620.0, 420.0);
/// Room kept free around the window for the taskbar and screen edges.
const SCREEN_MARGIN: f32 = 56.0;
const TITLE_HEIGHT: f32 = 52.0;
const NAV_WIDTH: f32 = 212.0;
const NAV_ROW: f32 = 40.0;
/// The shortest a navigation row gets on a small screen, so every row still fits.
const NAV_ROW_MIN: f32 = 28.0;
/// Space between navigation rows.
const NAV_GAP: f32 = 4.0;
/// Height of the search box above the navigation: a row's height, so they line up.
const SEARCH_HEIGHT: f32 = NAV_ROW;

/// Everything the settings window reads or changes this frame.
pub struct SettingsView<'a> {
    pub look: &'a Look,
    pub settings: &'a mut SettingsStore,
    pub catalog: &'a ModelCatalog,
    pub paths: &'a AppPaths,
    pub hotkey_problems: &'a [crate::hotkeys::HotkeyProblem],
    pub bridge_error: Option<&'a str>,
    pub provider_test: Option<&'a crate::state::ProviderTest>,
    pub memory: &'a dendri_agent::Memory,
    pub history: &'a dendri_agent::History,
    pub hearing: &'a crate::hearing_download::HearingDownload,
    pub commands: &'a mut Vec<Command>,
    pub screen: Vec2,
}

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    current: usize,
    notice: Option<String>,
    focus_pending: bool,
    /// What the user typed in the search box.
    query: String,
    /// Every heading and setting, read from the pages the first time a search needs it.
    index: Vec<Entry>,
}

impl SettingsWindow {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("dendri-settings")
    }

    pub fn show_window(&mut self) {
        self.open = true;
        self.focus_pending = true;
        // Settings can change while the window is shut, so the next search reads them afresh.
        self.index.clear();
    }

    /// Opens the window on the page with this id, or where it was if there is none.
    pub fn show_page(&mut self, id: &str) {
        if let Some(index) = page::all().iter().position(|page| page.id == id) {
            self.current = index;
        }
        self.show_window();
    }

    /// Whether the window is open on the page with this id.
    pub fn showing(&self, id: &str) -> bool {
        self.open
            && page::all()
                .get(self.current)
                .is_some_and(|page| page.id == id)
    }

    pub fn show(&mut self, ctx: &egui::Context, mut view: SettingsView<'_>) {
        if !self.open {
            return;
        }
        let size = fitted_size(view.screen);
        let position = ((view.screen - size) / 2.0).max(Vec2::ZERO).to_pos2();
        let builder = ViewportBuilder::default()
            .with_title("Dendri settings")
            .with_icon(window_icon())
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_inner_size(size)
            .with_position(position.round());
        let focus = std::mem::take(&mut self.focus_pending);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _class| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                self.open = false;
                return;
            }
            self.frame(ui, &mut view);
        });
    }

    fn frame(&mut self, ui: &mut Ui, view: &mut SettingsView<'_>) {
        let look = view.look;
        let full = ui.max_rect();
        let corner = look.theme.radius.window;
        let painter = ui.painter().clone();
        let time = look.clock(ui.ctx());
        painter.add(paint::gradient_shape(
            full,
            corner,
            color(look.theme.palette.sky_top),
            color(look.theme.palette.sky_bottom),
            paint::pixel(&painter),
        ));
        paint::sky(
            &painter.with_clip_rect(full.shrink(corner * 0.3)),
            full,
            look,
            time,
        );

        let title = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLE_HEIGHT));
        self.title_bar(ui, look, title);

        let body = Rect::from_min_max(Pos2::new(full.left(), title.bottom()), full.max)
            .shrink(look.theme.spacing.window_padding);
        let nav = Rect::from_min_size(body.min, Vec2::new(NAV_WIDTH, body.height()));
        let content = Rect::from_min_max(
            Pos2::new(nav.right() + look.theme.spacing.loose, body.top()),
            body.max,
        );
        self.nav(ui, look, nav, view.commands);
        if self.query.trim().is_empty() {
            self.page(ui, view, content);
        } else {
            self.results(ui, view, content);
        }
        if !look.reduce_motion {
            // The sky drifts; repaint every frame so the display's refresh paces it.
            ui.ctx().request_repaint();
        }
    }

    fn title_bar(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let drag = ui.interact(
            rect,
            ui.scope_id().with("title-drag"),
            Sense::click_and_drag(),
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let padding = look.theme.spacing.window_padding;
        let mascot_rect = Rect::from_center_size(
            Pos2::new(rect.left() + padding + 16.0, rect.center().y),
            Vec2::splat(34.0),
        );
        let pose = Pose {
            mood: Mood::Idle,
            previous: Mood::Idle,
            time: look.clock(ui.ctx()),
            mood_age: 10.0,
            look: Point::new(0.4, 0.0),
            hover: 0.0,
            press: 0.0,
            tuck: 0.0,
            edge: 0.0,
            talk: 0.0,
            hold: 0.0,
            point: 0.0,
            walk: 0.0,
            stride: 0.0,
            hear: 0.0,
            mull: 0.0,
        };
        let palette = dendri_mascot::theme::palette(&look.theme.mascot);
        paint::mascot(
            ui.painter(),
            mascot_rect,
            &dendri_mascot::draw(&pose, &palette),
        );
        ui.painter().text(
            Pos2::new(mascot_rect.right() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Settings",
            egui::FontId::proportional(look.theme.type_scale.title),
            look.ink(),
        );
        let close_area = Rect::from_center_size(
            Pos2::new(rect.right() - padding - 14.0, rect.center().y),
            Vec2::splat(32.0),
        );
        let close = ui
            .scope_builder(UiBuilder::new().max_rect(close_area), |ui| {
                widgets::icon_button(ui, look, "close", 30.0, Tone::Ghost, false)
            })
            .inner;
        if close.on_hover_text("Close").clicked() {
            self.open = false;
        }
    }

    /** The search box, then a row for each page, then Quit. Rows shrink on a
    small screen so Quit always fits. */
    fn nav(&mut self, ui: &mut Ui, look: &Look, rect: Rect, commands: &mut Vec<Command>) {
        let pages = page::all();
        if self.current >= pages.len() {
            self.current = 0;
        }
        let search = Rect::from_min_size(rect.min, Vec2::new(rect.width(), SEARCH_HEIGHT));
        self.search_box(ui, look, search);
        let first = search.bottom() + look.theme.spacing.normal;
        let rows = pages.len() + 1;
        let row_height =
            ((rect.bottom() - first) / rows as f32 - NAV_GAP).clamp(NAV_ROW_MIN, NAV_ROW);
        let row_at = |index: usize| {
            Rect::from_min_size(
                Pos2::new(rect.left(), first + index as f32 * (row_height + NAV_GAP)),
                Vec2::new(rect.width(), row_height),
            )
        };
        let searching = !self.query.trim().is_empty();
        let slide = look.glide(
            ui.ctx(),
            ui.scope_id().with("nav-selection"),
            row_at(self.current).top(),
            look.theme.motion.normal,
        );
        if !searching {
            let selection = Rect::from_min_size(
                Pos2::new(rect.left(), slide),
                Vec2::new(rect.width(), row_height),
            );
            paint::raised(
                ui.painter(),
                look,
                &Raised {
                    rect: selection,
                    corner: look.theme.radius.control,
                    top: color(look.theme.palette.surface_raised),
                    bottom: color(look.theme.palette.surface),
                    lift: 1.0,
                },
            );
        }
        for (index, entry) in pages.iter().enumerate() {
            let selected = !searching && index == self.current;
            if nav_row(
                ui,
                look,
                row_at(index),
                entry.id,
                entry.icon,
                entry.title,
                selected,
            ) {
                self.current = index;
                self.query.clear();
            }
        }
        if nav_row(
            ui,
            look,
            row_at(pages.len()),
            "quit",
            "close",
            "Quit Dendri",
            false,
        ) {
            commands.push(Command::Quit);
        }
    }

    /// The search box; `Esc` in it clears the search.
    fn search_box(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let field = widgets::search_pill(
            ui,
            look,
            rect,
            "settings-search",
            &mut self.query,
            "Search settings",
        );
        if field.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.query.clear();
        }
    }

    /** Every heading and setting that matches the search. Choosing one opens
    its page and scrolls to it. The pages are read for the index the first
    time a search needs it, drawn where nobody sees them and can touch them. */
    fn results(&mut self, ui: &mut Ui, view: &mut SettingsView<'_>, rect: Rect) {
        let look = view.look;
        let pages = page::all();
        if self.index.is_empty() {
            self.index = read_pages(ui, view, rect);
        }
        let titles: Vec<&str> = pages.iter().map(|page| page.title).collect();
        let found = settings_search::search(&self.index, &titles, &self.query);
        let mut chosen = None;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                widgets::heading(ui, look, "Search");
                ui.add_space(look.theme.spacing.normal);
                if found.is_empty() {
                    widgets::caption(
                        ui,
                        look,
                        format!("Nothing in Settings matches \"{}\".", self.query.trim()),
                    );
                    return;
                }
                let spec = widgets::ScrollSpec {
                    id_salt: "settings-search-results",
                    max_height: f32::INFINITY,
                    stick_to_bottom: false,
                };
                widgets::scroll(ui, look, &spec, |ui| {
                    for entry in &found {
                        let page_title = titles.get(entry.page).copied().unwrap_or_default();
                        if result_row(ui, look, entry, page_title) {
                            chosen = Some((entry.page, entry.title.clone()));
                        }
                        ui.add_space(look.theme.spacing.tight);
                    }
                });
            },
        );
        if let Some((page, title)) = chosen {
            self.current = page;
            self.query.clear();
            settings_search::show(ui, &title);
        }
    }

    fn page(&mut self, ui: &mut Ui, view: &mut SettingsView<'_>, rect: Rect) {
        let look = view.look;
        let Some(entry) = page::all().get(self.current) else {
            return;
        };
        let notice_height = if self.notice.is_some() { 36.0 } else { 0.0 };
        let page_rect = Rect::from_min_max(
            rect.min,
            Pos2::new(rect.right(), rect.bottom() - notice_height),
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(page_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                widgets::heading(ui, look, entry.title);
                ui.add_space(look.theme.spacing.normal);
                let spec = widgets::ScrollSpec {
                    id_salt: entry.id,
                    max_height: f32::INFINITY,
                    stick_to_bottom: false,
                };
                widgets::scroll(ui, look, &spec, |ui| {
                    let mut context = PageContext {
                        look,
                        settings: view.settings,
                        catalog: view.catalog,
                        paths: view.paths,
                        hotkey_problems: view.hotkey_problems,
                        bridge_error: view.bridge_error,
                        provider_test: view.provider_test,
                        memory: view.memory,
                        history: view.history,
                        hearing: view.hearing,
                        commands: view.commands,
                        notice: &mut self.notice,
                    };
                    (entry.show)(ui, &mut context);
                });
            },
        );
        let Some(notice) = self.notice.clone() else {
            return;
        };
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.bottom() - notice_height + 6.0),
            rect.max,
        );
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new(notice).color(look.ink_soft()));
                if widgets::icon_button(ui, look, "close", 22.0, Tone::Ghost, false).clicked() {
                    self.notice = None;
                }
            });
        });
    }
}

/** One navigation row: icon and title, sliding a little on hover. Returns
whether it was clicked. */
fn nav_row(
    ui: &mut Ui,
    look: &Look,
    row: Rect,
    id: &str,
    icon_id: &str,
    title: &str,
    selected: bool,
) -> bool {
    let response = ui.interact(row, ui.scope_id().with(("nav", id)), Sense::click());
    let hover = look.ease(
        ui.ctx(),
        response.id,
        response.hovered(),
        look.theme.motion.fast,
    );
    let shift = hover * look.theme.motion.hover_lift;
    let icon_rect = Rect::from_center_size(
        Pos2::new(row.left() + 22.0 + shift, row.center().y),
        Vec2::splat(20.0),
    );
    let ink = if selected {
        look.ink()
    } else {
        look.ink_soft()
    };
    let frame = IconFrame {
        rect: icon_rect,
        color: ink,
        accent: look.accent(),
        hover,
        press: 0.0,
        active: if selected { 1.0 } else { 0.0 },
        time: look.clock(ui.ctx()),
    };
    icon::paint(ui.painter(), icon_id, &frame);
    ui.painter().text(
        Pos2::new(icon_rect.right() + 12.0, row.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(look.theme.type_scale.body),
        ink,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// One search result: the setting, then its page and explanation. Returns whether it was clicked.
fn result_row(ui: &mut Ui, look: &Look, entry: &Entry, page_title: &str) -> bool {
    let card = widgets::card(ui, look, |ui| {
        ui.label(RichText::new(&entry.title).color(look.ink()).strong());
        let place = if entry.detail.is_empty() {
            page_title.to_owned()
        } else {
            format!("{page_title} \u{00B7} {}", entry.detail)
        };
        ui.label(
            RichText::new(place)
                .size(look.theme.type_scale.small + 0.5)
                .color(look.ink_soft()),
        );
    });
    let id = ui.scope_id().with(("result", entry.page, &entry.title));
    ui.interact(card.response.rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/** Draws every page once where it is neither seen nor touched, so the
widgets on it report their headings and settings to the search index. A
page drawn this way cannot change anything: it takes no clicks or keys, and
anything it asks the app to do is dropped. */
fn read_pages(ui: &mut Ui, view: &mut SettingsView<'_>, rect: Rect) -> Vec<Entry> {
    let mut index = Vec::new();
    for (number, entry) in page::all().iter().enumerate() {
        let mut ignored_commands = Vec::new();
        let mut ignored_notice = None;
        let mut hidden = ui.new_child(
            UiBuilder::new()
                .id_salt(("settings-search-reading", entry.id))
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min))
                .invisible(),
        );
        settings_search::start_recording(&hidden, number);
        let mut context = PageContext {
            look: view.look,
            settings: view.settings,
            catalog: view.catalog,
            paths: view.paths,
            hotkey_problems: view.hotkey_problems,
            bridge_error: view.bridge_error,
            provider_test: view.provider_test,
            memory: view.memory,
            history: view.history,
            hearing: view.hearing,
            commands: &mut ignored_commands,
            notice: &mut ignored_notice,
        };
        (entry.show)(&mut hidden, &mut context);
        index.extend(settings_search::finish_recording(&hidden));
    }
    index
}

/// The app icon for the settings window's taskbar entry.
pub fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/brand/icon.png"))
        .unwrap_or_default()
}

/** The window's size on a screen of `screen` points: the full size where it fits,
smaller on a laptop at 150% scale so nothing runs past the screen or under
the taskbar. An unknown screen size keeps the full size. */
fn fitted_size(screen: Vec2) -> Vec2 {
    if screen.x <= 0.0 || screen.y <= 0.0 {
        return SIZE;
    }
    (screen - Vec2::splat(SCREEN_MARGIN))
        .min(SIZE)
        .max(MIN_SIZE)
        .round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_read_into_the_search_index_without_changing_anything() {
        let folder = std::env::temp_dir().join(format!("dendri-search-{}", std::process::id()));
        let paths = AppPaths::at(&folder.join("config"), &folder.join("data"));
        let settings_file = folder.join("settings.toml");
        let mut settings = SettingsStore::load(&settings_file).expect("settings start empty");
        let catalog = ModelCatalog::default();
        let memory = dendri_agent::Memory::in_memory();
        let history = dendri_agent::History::in_memory();
        let hearing = crate::hearing_download::HearingDownload::new(std::env::temp_dir(), None);
        let mut commands = Vec::new();
        let look = Look::new(dendri_core::Theme::built_in(), true);
        let ctx = egui::Context::default();
        look.apply(&ctx);
        let mut index = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut view = SettingsView {
                look: &look,
                settings: &mut settings,
                catalog: &catalog,
                paths: &paths,
                hotkey_problems: &[],
                bridge_error: None,
                provider_test: None,
                memory: &memory,
                history: &history,
                hearing: &hearing,
                commands: &mut commands,
                screen: SIZE,
            };
            index = read_pages(ui, &mut view, ui.max_rect());
        });
        output.textures_delta.clear();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(
            commands.is_empty(),
            "reading pages asked the app for {commands:?}"
        );
        assert!(!settings.is_dirty(), "reading pages changed a setting");
        let pages = page::all();
        for (number, page) in pages.iter().enumerate() {
            assert!(
                index.iter().any(|entry| entry.page == number),
                "nothing on {} was indexed",
                page.id
            );
        }
        let titles: Vec<&str> = pages.iter().map(|page| page.title).collect();
        let found = settings_search::search(&index, &titles, "instructions");
        assert!(found.iter().any(|entry| entry.title == "Your instructions"));
    }

    /** Every page fits the narrowest window, even with long provider lines
    such as a CLI's full path, so nothing runs past the right edge. */
    #[test]
    fn every_page_fits_the_narrowest_window() {
        let folder = std::env::temp_dir().join(format!("dendri-fit-{}", std::process::id()));
        let paths = AppPaths::at(&folder.join("config"), &folder.join("data"));
        let mut settings =
            SettingsStore::load(&folder.join("settings.toml")).expect("settings start empty");
        let mut catalog = ModelCatalog::default();
        let long_path = "C:\\Users\\Somebody With A Long Name\\AppData\\Local\\agy\\bin\\agy.exe, connected to Dendri's tools";
        catalog.reset(
            1,
            [
                ("agy", "Gemini (Antigravity CLI)"),
                ("local:ollama", "Ollama (on this computer)"),
            ]
            .into_iter()
            .map(|(id, name)| (id.to_owned(), name.to_owned(), Default::default())),
        );
        catalog.set_status(
            1,
            "agy",
            dendri_agent::ProviderStatus::Ready {
                detail: long_path.into(),
            },
        );
        catalog.set_status(
            1,
            "local:ollama",
            dendri_agent::ProviderStatus::Missing {
                detail: "Not running at http://localhost:11434/v1. Start Ollama, then download a model, such as with `ollama pull qwen3`.".into(),
            },
        );
        let memory = dendri_agent::Memory::in_memory();
        let history = dendri_agent::History::in_memory();
        let hearing = crate::hearing_download::HearingDownload::new(std::env::temp_dir(), None);
        let look = Look::new(dendri_core::Theme::built_in(), true);
        let spacing = &look.theme.spacing;
        let ctx = egui::Context::default();
        look.apply(&ctx);
        let mut too_wide = Vec::new();
        for window in [MIN_SIZE.x, SIZE.x] {
            let width = window - 2.0 * spacing.window_padding - NAV_WIDTH - spacing.loose;
            // Rows decide whether to stack from the frame before, so the second frame is the one judged.
            for frame in 0..2 {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    for entry in page::all() {
                        let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(width, 4000.0));
                        let mut page_ui = ui.new_child(
                            UiBuilder::new()
                                .id_salt(("fit", entry.id))
                                .max_rect(rect)
                                .layout(Layout::top_down(Align::Min))
                                .invisible(),
                        );
                        let mut commands = Vec::new();
                        let mut notice = None;
                        let mut context = PageContext {
                            look: &look,
                            settings: &mut settings,
                            catalog: &catalog,
                            paths: &paths,
                            hotkey_problems: &[],
                            bridge_error: None,
                            provider_test: None,
                            memory: &memory,
                            history: &history,
                            hearing: &hearing,
                            commands: &mut commands,
                            notice: &mut notice,
                        };
                        (entry.show)(&mut page_ui, &mut context);
                        let used = page_ui.min_rect().width();
                        if frame == 1 && used > width + 0.5 {
                            too_wide.push(format!("{} is {used:.0} wide in {width:.0}", entry.id));
                        }
                    }
                });
                output.textures_delta.clear();
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
        assert!(too_wide.is_empty(), "pages run past the edge: {too_wide:?}");
    }

    /** Draws every Settings page at 100%, 125% and 150% scale with long
    Windows paths, as pictures to look over by eye. Run it with
    `DENDRI_SNAPSHOT_DIR` set to a folder and `--ignored`. */
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_every_page_for_a_look() {
        let Some(out) = std::env::var_os("DENDRI_SNAPSHOT_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(&out).expect("the picture folder can be made");
        let folder = std::env::temp_dir().join(format!("dendri-look-{}", std::process::id()));
        let paths = AppPaths::at(
            std::path::Path::new(
                "C:\\Users\\Cresmar Mat-an\\AppData\\Roaming\\Cresmar\\Dendri\\config",
            ),
            std::path::Path::new(
                "C:\\Users\\Cresmar Mat-an\\AppData\\Local\\Cresmar\\Dendri\\data",
            ),
        );
        let mut settings =
            SettingsStore::load(&folder.join("settings.toml")).expect("settings start empty");
        let mut catalog = ModelCatalog::default();
        let providers = [
            ("agy", "Gemini (Antigravity CLI)", "C:\\Users\\Cresmar Mat-an\\AppData\\Local\\agy\\bin\\agy.exe, connected to Dendri's tools", true),
            ("claude-cli", "Claude (Claude Code CLI)", "C:\\Users\\Cresmar Mat-an\\.local\\bin\\claude.exe", true),
            ("codex-cli", "OpenAI (Codex CLI)", "C:\\Users\\Cresmar Mat-an\\AppData\\Roaming\\npm\\codex.cmd", true),
            ("local:ollama", "Ollama (on this computer)", "Not running at http://localhost:11434/v1. Start Ollama, then download a model, such as with `ollama pull qwen3`.", false),
            ("local:lmstudio", "LM Studio (on this computer)", "Not running at http://localhost:1234/v1. Open LM Studio, load a model and turn on its local server.", false),
        ];
        let models = |names: &[&str]| {
            Ok(names
                .iter()
                .map(|name| dendri_agent::ModelInfo {
                    id: (*name).to_owned(),
                    label: (*name).to_owned(),
                    description: String::new(),
                })
                .collect())
        };
        /* The second look finds Codex being asked again and Antigravity waiting
        its turn, so the pictures show live progress over the last list. */
        for generation in [1, 2] {
            catalog.reset(
                generation,
                providers.iter().map(|(id, name, _, program)| {
                    (
                        (*id).to_owned(),
                        (*name).to_owned(),
                        dendri_agent::ProviderHelp {
                            is_program: *program,
                            ..Default::default()
                        },
                    )
                }),
            );
            for (id, _, detail, program) in providers {
                let status = if program {
                    dendri_agent::ProviderStatus::Ready {
                        detail: detail.into(),
                    }
                } else {
                    dendri_agent::ProviderStatus::Missing {
                        detail: detail.into(),
                    }
                };
                catalog.set_status(generation, id, status);
            }
            catalog.set_models(
                generation,
                "claude-cli",
                models(&["Opus", "Sonnet", "Haiku"]),
            );
            if generation == 1 {
                catalog.set_models(
                    generation,
                    "codex-cli",
                    models(&["gpt-5.5", "gpt-5.5-codex", "gpt-5.4-mini"]),
                );
            }
        }
        catalog.set_listing(
            2,
            "codex-cli",
            crate::events::ListingStep::Asking { attempt: 2 },
        );
        catalog.set_listing(2, "agy", crate::events::ListingStep::Queued);
        settings
            .update(|agent: &mut dendri_agent::AgentSettings| {
                agent.provider = "claude-cli".into();
                agent.model = "Sonnet".into();
            })
            .expect("the chosen model is stored");
        let memory = dendri_agent::Memory::in_memory();
        let history = dendri_agent::History::in_memory();
        let hearing = crate::hearing_download::HearingDownload::new(std::env::temp_dir(), None);
        let look = Look::new(dendri_core::Theme::built_in(), true);
        // A key test under way, so the Providers page shows its progress line.
        let testing = crate::state::ProviderTest {
            running: true,
            result: None,
        };
        // `DENDRI_SNAPSHOT_PAGES` can name a few pages, such as `models,keys`, to draw only those.
        let wanted = std::env::var("DENDRI_SNAPSHOT_PAGES").unwrap_or_default();
        let wanted: Vec<&str> = wanted.split(',').filter(|id| !id.is_empty()).collect();
        // Tall enough that every page shows whole, so nothing hides below the fold.
        let window = Vec2::new(SIZE.x, 3400.0);
        for scale in [1.0_f32, 1.25, 1.5] {
            for (number, entry) in page::all().iter().enumerate() {
                if !wanted.is_empty() && !wanted.contains(&entry.id) {
                    continue;
                }
                let ctx = egui::Context::default();
                look.apply(&ctx);
                ctx.set_pixels_per_point(scale);
                let mut renderer = crate::software_render::SoftwareRenderer::default();
                let mut window_state = SettingsWindow {
                    open: true,
                    current: number,
                    ..SettingsWindow::default()
                };
                let mut picture = None;
                for _ in 0..3 {
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, window)),
                        ..Default::default()
                    };
                    let mut commands = Vec::new();
                    let mut output = ctx.run_ui(input, |ui| {
                        let mut view = SettingsView {
                            look: &look,
                            settings: &mut settings,
                            catalog: &catalog,
                            paths: &paths,
                            hotkey_problems: &[],
                            bridge_error: None,
                            provider_test: Some(&testing),
                            memory: &memory,
                            history: &history,
                            hearing: &hearing,
                            commands: &mut commands,
                            screen: window,
                        };
                        window_state.frame(ui, &mut view);
                    });
                    renderer.update(&output.textures_delta);
                    output.textures_delta.clear();
                    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                    picture = Some(renderer.render(
                        &primitives,
                        output.pixels_per_point,
                        (window.x * scale).round() as u32,
                        (window.y * scale).round() as u32,
                        [40, 40, 48, 255],
                    ));
                }
                let name = format!("{}-{}.png", entry.id, (scale * 100.0).round());
                picture
                    .expect("three frames were drawn")
                    .save(out.join(name))
                    .expect("the picture is written");
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_window_fits_a_scaled_laptop_screen() {
        // A 1366 by 768 screen at 150% scale is about 911 by 512 points.
        let laptop = fitted_size(Vec2::new(911.0, 512.0));
        assert_eq!(laptop, Vec2::new(911.0, 512.0) - Vec2::splat(SCREEN_MARGIN));
        // A 1920 by 1080 screen at 200% only needs the height trimmed.
        let tall = fitted_size(Vec2::new(960.0, 540.0));
        assert_eq!(tall, Vec2::new(SIZE.x, 540.0 - SCREEN_MARGIN));
        // Never smaller than the pages can lay out in, even on a tiny screen.
        assert_eq!(fitted_size(Vec2::new(500.0, 300.0)), MIN_SIZE);
        assert_eq!(fitted_size(Vec2::new(2560.0, 1440.0)), SIZE);
        assert_eq!(fitted_size(Vec2::ZERO), SIZE);
    }
}
