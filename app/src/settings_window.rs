/*!
    The settings window: a frameless panel over the sky gradient, a
    left column with a search box, every page from the page catalog and Quit,
    and the chosen page or the search results on the right. Pages are found by
    the build step, so adding one is adding one file under src/pages, and its
    settings are searchable without listing them anywhere else.
*/

use dendri_core::i18n::t;
use dendri_core::tr;
use egui::{
    Align, Layout, Pos2, Rect, RichText, Sense, Ui, UiBuilder, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId,
};

use crate::click_through::ClickThrough;
use crate::icon::{self, IconFrame};
use crate::look::{color, Look};
use crate::pace;
use crate::page::{self, Command, PageContext};
use crate::paint::{self, Raised};
use crate::panel;
use crate::settings_search::{self, Entry};
use crate::unfold::{Origin, Unfolding};
use crate::widgets::{self, Tone};

const SIZE: Vec2 = Vec2::new(880.0, 600.0);
/// The least the window shrinks to on a small or highly scaled screen.
const MIN_SIZE: Vec2 = Vec2::new(620.0, 420.0);
const NAV_WIDTH: f32 = 212.0;
const NAV_ROW: f32 = 36.0;
/// Space between navigation rows.
const NAV_GAP: f32 = 4.0;
/// Height of the search box above the navigation.
const SEARCH_HEIGHT: f32 = 40.0;

/// The window's title. The taskbar shows it, and the app finds the window by it.
const TITLE: &str = "Dendri settings";

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    /// How far it has come out of its button. It is still going back in for a moment after closing.
    unfolding: Unfolding,
    clicks: ClickThrough,
    current: usize,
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
        self.forget_index();
    }

    /// Has the next search read the pages again, such as after their language changed.
    pub fn forget_index(&mut self) {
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

    /// What the window is doing, for the log, while it moves.
    pub fn motion(&self) -> Option<&'static str> {
        self.unfolding.is_moving().then_some(if self.open {
            "Settings opening"
        } else {
            "Settings closing"
        })
    }

    /// Whether any of the window is on the screen, a closing one included.
    pub fn is_shown(&self) -> bool {
        self.open || self.unfolding.is_shown()
    }

    /** Shows the window, centered on a screen of `screen` points, while it is
    open. It comes out of `origin` and goes back into it; `dendri` is Dendri's
    window. */
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        page: &mut PageContext<'_>,
        screen: Vec2,
        origin: Origin,
        dendri: Rect,
    ) {
        let size = panel::fitted(SIZE, MIN_SIZE, screen);
        let position = ((screen - size) / 2.0).max(Vec2::ZERO).to_pos2();
        let opens = Rect::from_min_size(position.round(), size);
        let look = page.look;
        let shown = self
            .unfolding
            .step(ctx, look, self.open, opens, origin, dendri);
        let Some(shown) = shown else {
            // A new window starts out catching clicks.
            self.clicks = ClickThrough::default();
            return;
        };
        let builder = ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(window_icon())
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_inner_size(shown.window.size())
            .with_position(shown.window.min);
        let focus = std::mem::take(&mut self.focus_pending);
        pace::show_window(ctx, Self::id(), "settings", builder, |ui| {
            if focus {
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.ctx().input(|input| input.viewport().close_requested()) {
                self.open = false;
            }
            // The user may have moved the window.
            let window = ui
                .ctx()
                .input(|input| input.viewport().inner_rect)
                .map_or(shown.window.min, |window| window.min);
            let bubble = self.unfolding.paint(ui, look, shown.inner(), window);
            if self.unfolding.is_filled() {
                let place = UiBuilder::new().max_rect(shown.inner());
                ui.scope_builder(place, |ui| {
                    ui.shrink_clip_rect(bubble.rect);
                    self.frame(ui, page);
                });
                self.unfolding.cover(ui, look, &bubble);
            }
            // A closing window is only a picture, so nothing in it takes a click.
            let hits = [bubble.rect];
            let hits: &[Rect] = if self.open { &hits } else { &[] };
            self.clicks.update(ui.ctx(), TITLE, hits);
        });
    }

    fn frame(&mut self, ui: &mut Ui, page: &mut PageContext<'_>) {
        let look = page.look;
        let full = ui.max_rect();
        panel::backdrop(ui, look);

        let title = Rect::from_min_size(full.min, Vec2::new(full.width(), panel::TITLE_HEIGHT));
        if panel::title_bar(ui, look, title, t("Settings")) {
            self.open = false;
        }

        let body = Rect::from_min_max(Pos2::new(full.left(), title.bottom()), full.max)
            .shrink(look.theme.spacing.window_padding);
        let nav = Rect::from_min_size(body.min, Vec2::new(NAV_WIDTH, body.height()));
        let content = Rect::from_min_max(
            Pos2::new(nav.right() + look.theme.spacing.loose, body.top()),
            body.max,
        );
        self.nav(ui, look, nav, page.commands);
        if self.query.trim().is_empty() {
            self.page(ui, page, content);
        } else {
            self.results(ui, page, content);
        }
    }

    /// The search box, then the list of pages.
    fn nav(&mut self, ui: &mut Ui, look: &Look, rect: Rect, commands: &mut Vec<Command>) {
        if self.current >= page::all().len() {
            self.current = 0;
        }
        let search = Rect::from_min_size(rect.min, Vec2::new(rect.width(), SEARCH_HEIGHT));
        self.search_box(ui, look, search);
        let list = Rect::from_min_max(
            Pos2::new(rect.left(), search.bottom() + look.theme.spacing.normal),
            rect.max,
        );
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            // On a small screen there are more pages than fit, so the rows scroll.
            let spec = widgets::ScrollSpec {
                id_salt: "nav",
                max_height: list.height(),
                stick_to_bottom: false,
            };
            widgets::scroll(ui, look, &spec, |ui| self.nav_rows(ui, look, commands));
        });
    }

    /// A row for each page, then Quit.
    fn nav_rows(&mut self, ui: &mut Ui, look: &Look, commands: &mut Vec<Command>) {
        let pages = page::all();
        let height = (pages.len() + 1) as f32 * (NAV_ROW + NAV_GAP) - NAV_GAP;
        let (rows, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let row_at = |index: usize| {
            Rect::from_min_size(
                Pos2::new(rows.left(), rows.top() + index as f32 * (NAV_ROW + NAV_GAP)),
                Vec2::new(rows.width(), NAV_ROW),
            )
        };
        let searching = !self.query.trim().is_empty();
        let slide = look.glide(
            ui.ctx(),
            ui.scope_id().with("nav-selection"),
            row_at(self.current).top() - rows.top(),
            look.theme.motion.normal,
        );
        if !searching {
            let selection = Rect::from_min_size(
                Pos2::new(rows.left(), rows.top() + slide),
                Vec2::new(rows.width(), NAV_ROW),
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
                t(entry.title),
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
            t("Quit Dendri"),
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
    fn results(&mut self, ui: &mut Ui, page: &mut PageContext<'_>, rect: Rect) {
        let look = page.look;
        let pages = page::all();
        if self.index.is_empty() {
            self.index = read_pages(ui, page, rect);
        }
        let titles: Vec<&str> = pages.iter().map(|page| t(page.title)).collect();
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
                        tr!("Nothing in Settings matches \"{}\".", self.query.trim()),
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

    fn page(&mut self, ui: &mut Ui, page: &mut PageContext<'_>, rect: Rect) {
        let look = page.look;
        let Some(entry) = page::all().get(self.current) else {
            return;
        };
        let notice_height = if page.notice.is_some() { 36.0 } else { 0.0 };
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
                    (entry.show)(ui, page);
                });
            },
        );
        let Some(notice) = page.notice.clone() else {
            return;
        };
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.bottom() - notice_height + 6.0),
            rect.max,
        );
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new(t(&notice)).color(look.ink_soft()));
                if widgets::icon_button(ui, look, "close", 22.0, Tone::Ghost, false).clicked() {
                    *page.notice = None;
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
        ui.label(look.strong(&entry.title));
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
fn read_pages(ui: &mut Ui, page: &mut PageContext<'_>, rect: Rect) -> Vec<Entry> {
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
            settings: page.settings,
            commands: &mut ignored_commands,
            notice: &mut ignored_notice,
            ..*page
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

#[cfg(test)]
mod tests {
    use dendri_core::Shade;

    use super::*;
    use crate::page_stage::{self, Stage};

    #[test]
    fn every_page_is_read_into_the_search_index_without_changing_anything() {
        let mut stage = Stage::new("search", Shade::Light);
        let mut index = Vec::new();
        stage.run(SIZE, |ui, page| {
            index = read_pages(ui, page, ui.max_rect());
        });
        assert!(
            stage.commands.is_empty(),
            "reading pages asked the app for {:?}",
            stage.commands
        );
        assert!(
            !stage.settings.is_dirty(),
            "reading pages changed a setting"
        );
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
        let mut too_wide = Vec::new();
        for language in dendri_core::i18n::languages() {
            let mut stage = Stage::new("fit", Shade::Light);
            stage.fill_catalog();
            stage.fill_history();
            stage.fill_plans();
            let spacing = stage.look.theme.spacing.clone();
            for window in [MIN_SIZE.x, SIZE.x] {
                let width = window - 2.0 * spacing.window_padding - NAV_WIDTH - spacing.loose;
                let mut found = Vec::new();
                dendri_core::i18n::in_language(language.code, || {
                    stage.run(SIZE, |ui, context| {
                        found.clear();
                        for entry in page::all() {
                            let rect =
                                Rect::from_min_size(ui.max_rect().min, Vec2::new(width, 4000.0));
                            let mut page_ui = ui.new_child(
                                UiBuilder::new()
                                    .id_salt(("fit", entry.id))
                                    .max_rect(rect)
                                    .layout(Layout::top_down(Align::Min))
                                    .invisible(),
                            );
                            (entry.show)(&mut page_ui, context);
                            let used = page_ui.min_rect().width();
                            if used > width + 0.5 {
                                found.push(format!(
                                    "{} in {} is {used:.0} wide in {width:.0}",
                                    entry.id, language.code
                                ));
                            }
                        }
                    });
                });
                too_wide.append(&mut found);
            }
        }
        assert!(too_wide.is_empty(), "pages run past the edge: {too_wide:?}");
    }

    /** Every word of every page has a translation in every language. Names,
    paths and what a program reports come as ready text and are not looked up. */
    #[test]
    fn every_page_is_translated() {
        for language in dendri_core::i18n::languages().iter().skip(1) {
            let mut stage = Stage::new("words", Shade::Light);
            stage.fill_catalog();
            stage.fill_history();
            stage.fill_plans();
            let missing = dendri_core::i18n::missing_in(language.code, || {
                stage.run(SIZE, |ui, page| {
                    let mut window = SettingsWindow::default();
                    window.frame(ui, page);
                    read_pages(ui, page, ui.max_rect());
                });
            });
            assert!(
                missing.is_empty(),
                "{} has no words for: {missing:#?}",
                language.code
            );
        }
    }

    /** Draws every Settings page in both looks at 100% and 150% scale with
    long Windows paths, as pictures to look over by eye. Run it with
    `DENDRI_SNAPSHOT_DIR` set to a folder and `--ignored`. */
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_every_page_for_a_look() {
        let Some(out) = page_stage::picture_folder() else {
            return;
        };
        // Tall enough that every page shows whole, so nothing hides below the fold.
        let window = Vec2::new(SIZE.x, 3400.0);
        for (shade, language, scale) in [
            (Shade::Light, "en", 1.0_f32),
            (Shade::Dark, "en", 1.0),
            (Shade::Light, "fil", 1.5),
        ] {
            let mut stage = Stage::new("look", shade);
            stage.fill_catalog();
            stage.fill_history();
            stage.fill_plans();
            for (number, entry) in page::all().iter().enumerate() {
                if !page_stage::wanted(entry.id) {
                    continue;
                }
                let mut settings_window = SettingsWindow {
                    open: true,
                    current: number,
                    ..SettingsWindow::default()
                };
                let picture = dendri_core::i18n::in_language(language, || {
                    stage.picture(window, scale, |ui, page| settings_window.frame(ui, page))
                });
                let name = format!("{}-{shade:?}-{language}.png", entry.id);
                picture
                    .save(out.join(name))
                    .expect("the picture is written");
            }
        }
    }
}
