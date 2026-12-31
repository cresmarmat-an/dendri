/*!
    The drawing tools beside the prompt bar: a row of tools and a row of colors
    with the thickness, undo and delete. They are as large as the bar's own
    buttons and sit in the same columns, counted from the side of Settings.
*/

use std::time::Instant;

use dendri_agent::drawing::Board;
use dendri_core::i18n::t;
use dendri_core::tr;
use egui::{Id, Painter, Pos2, Rect, Response, Stroke, Ui, UiBuilder, Vec2};

use super::tools::{COLORS, TOOLS, WIDTHS};
use super::Sketch;
use crate::icon::{polyline, IconFrame};
use crate::look::{color, contrasting, Look};
use crate::widgets::{self, Tone};

/// Rows of buttons.
const ROWS: usize = 2;
/// How much of its button a color fills, and how much once it is chosen.
const SWATCH: f32 = 0.42;
const SWATCH_CHOSEN: f32 = 0.46;
/// How much later each button arrives than the one before it, as a share of the way.
const STAGGER: f32 = 0.05;

/// Where the tools go and what they look like.
pub struct StripView<'a> {
    pub look: &'a Look,
    pub sketch: &'a Sketch,
    pub board: &'a Board,
    /// The corner of the bar's row they line up with: right, and the edge facing them.
    pub area: Rect,
    /// Width of a button, the same as the bar's.
    pub button: f32,
    /// Middle of the button that opens them, where they come from.
    pub from: Pos2,
}

/// The height the tools take with buttons this large.
pub fn height(button: f32, gap: f32) -> f32 {
    button * ROWS as f32 + gap * (ROWS - 1) as f32
}

/// Shows the tools, adds where they are to `hits`, and says whether one was pressed.
pub fn show(ui: &mut Ui, view: &StripView<'_>, hits: &mut Vec<Rect>) -> bool {
    let StripView {
        look,
        sketch,
        board,
        ..
    } = *view;
    let grid = Grid::new(ui, view);
    let mut pressed = false;
    let chosen = sketch.tool();
    for (index, tool) in TOOLS.iter().enumerate() {
        let on = chosen.id == tool.id;
        let tone = if on { Tone::Accent } else { Tone::Raised };
        let button = grid.place(ui, 0, TOOLS.len() - 1 - index, true, |ui| {
            widgets::icon_button(ui, look, tool.icon, view.button, tone, on)
        });
        hits.push(button.rect);
        if button.on_hover_text(t(tool.name)).clicked() {
            sketch.choose(tool);
            pressed = true;
        }
    }
    let settings = sketch.settings();
    let chosen = super::tools::ink(&settings.color);
    let first = TOOLS.len() - 1;
    for (index, (name, ink)) in COLORS.iter().enumerate() {
        let on = *ink == chosen;
        let button = grid.place(ui, 1, first - index, true, |ui| {
            let paint = |painter: &Painter, frame: &IconFrame| {
                swatch(painter, frame, color(*ink), view.button, on);
            };
            widgets::round_button(ui, look, view.button, Tone::Raised, on, paint)
        });
        hits.push(button.rect);
        if button.on_hover_text(t(name)).clicked() {
            sketch.choose_color(name);
            pressed = true;
        }
    }
    let width = grid.place(ui, 1, first - COLORS.len(), true, |ui| {
        let paint = |painter: &Painter, frame: &IconFrame| {
            thickness(painter, frame, sketch.width());
        };
        widgets::round_button(ui, look, view.button, Tone::Raised, false, paint)
    });
    hits.push(width.rect);
    if width.on_hover_text(t("Thickness")).clicked() {
        sketch.next_width();
        pressed = true;
    }
    let undo = grid.place(ui, 1, 1, sketch.can_undo(), |ui| {
        widgets::icon_button(ui, look, "undo", view.button, Tone::Raised, false)
    });
    hits.push(undo.rect);
    if undo.on_hover_text(t("Undo")).clicked() {
        sketch.undo(board, Instant::now());
        pressed = true;
    }
    let picked = sketch.picked().len();
    let (tone, hint) = match picked {
        0 => (Tone::Raised, t("Clear the drawings").to_owned()),
        1 => (Tone::Danger, t("Delete the picked drawing").to_owned()),
        _ => (Tone::Danger, tr!("Delete the {} picked drawings", picked)),
    };
    let delete = grid.place(ui, 1, 0, board.any_shown(), |ui| {
        widgets::icon_button(ui, look, "trash", view.button, tone, picked > 0)
    });
    hits.push(delete.rect);
    if delete.on_hover_text(hint).clicked() {
        sketch.delete(board, Instant::now());
        pressed = true;
    }
    pressed
}

/// Columns counted from the right, each a button wide, in rows from the top.
struct Grid<'a> {
    view: &'a StripView<'a>,
    /// Space between columns: the bar's own, or less where the bar is narrow.
    gap: f32,
    /// 0 to 1, how far the tools have come out of their button.
    arrived: f32,
}

impl<'a> Grid<'a> {
    fn new(ui: &Ui, view: &'a StripView<'a>) -> Self {
        let columns = TOOLS.len() as f32;
        let room = (view.area.width() - columns * view.button) / (columns - 1.0);
        let id = Id::unique(("dendri-sketch-tools", view.sketch.session()));
        Self {
            view,
            gap: ui.spacing().item_spacing.x.min(room).max(0.0),
            arrived: view.look.arrival(ui.ctx(), id, view.look.theme.motion.slow),
        }
    }

    /// Puts one button in its place, on its way there from the button that opens the tools.
    fn place(
        &self,
        ui: &mut Ui,
        row: usize,
        column: usize,
        enabled: bool,
        button: impl FnOnce(&mut Ui) -> Response,
    ) -> Response {
        let area = self.view.area;
        let size = self.view.button;
        let step = size + self.gap;
        let there = Pos2::new(
            area.right() - size / 2.0 - column as f32 * step,
            area.top() + size / 2.0 + row as f32 * step,
        );
        let late = STAGGER * (row + column) as f32;
        let share = (self.arrived * (1.0 + late) - late).clamp(0.0, 1.0);
        let center = self.view.from.lerp(there, share);
        let cell = Rect::from_center_size(center, Vec2::splat(size));
        ui.scope_builder(UiBuilder::new().max_rect(cell), |ui| {
            ui.multiply_opacity(share);
            if !enabled {
                ui.disable();
            }
            button(ui)
        })
        .inner
    }
}

/// A disc of one color, with a ring around it when it is the chosen one.
fn swatch(painter: &Painter, frame: &IconFrame, ink: egui::Color32, button: f32, chosen: bool) {
    let center = frame.rect.center();
    let grow = 1.0 + 0.12 * frame.hover - 0.1 * frame.press;
    let share = SWATCH + (SWATCH_CHOSEN - SWATCH) * frame.active;
    let radius = button * share / 2.0 * grow;
    painter.circle_filled(center, radius, ink);
    // A hairline keeps a white disc on a white button in sight.
    let edge = contrasting(ink).gamma_multiply(0.35);
    painter.circle_stroke(center, radius, Stroke::new(1.0, edge));
    if chosen {
        let ring = Stroke::new(2.0, frame.accent.gamma_multiply(frame.active));
        painter.circle_stroke(center, button * 0.36, ring);
    }
}

/// A stroke as thick as the lines will be.
fn thickness(painter: &Painter, frame: &IconFrame, points: f32) {
    // The thickest still fits its button.
    let widest = WIDTHS.iter().copied().fold(points, f32::max);
    let width = points.min(points / widest * frame.unit() * 10.0).max(1.5);
    let rise = 1.5 * frame.hover;
    let ends = [frame.at(4.5, 15.0 + rise), frame.at(19.5, 9.0 - rise)];
    polyline(painter, &ends, Stroke::new(width, frame.color));
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use dendri_core::i18n::{in_language, languages, missing_in};
    use dendri_core::Shade;

    use super::*;
    use crate::page_stage::Stage;
    use crate::sketch::tools::tool;
    use crate::sketch::SketchSettings;

    const BUTTON: f32 = 36.0;
    /// The narrowest and the usual prompt bar.
    const WIDTHS: [f32; 2] = [420.0, 560.0];

    /// Drawing turned on, with two circles drawn and both picked.
    fn picked() -> (Sketch, Board) {
        let (sketch, board) = (Sketch::new(SketchSettings::default()), Board::new(true));
        sketch.start();
        sketch.choose(tool("circle"));
        for x in [0.0, 200.0] {
            sketch.press([x, 0.0], 1.0);
            sketch.pull([x + 90.0, 90.0]);
            sketch.let_go(&board, false, Instant::now());
        }
        sketch.choose(tool("eraser"));
        sketch.press([-20.0, -20.0], 1.0);
        sketch.pull([400.0, 200.0]);
        sketch.let_go(&board, false, Instant::now());
        (sketch, board)
    }

    /// Shows the tools once they have arrived and returns where their buttons are.
    fn buttons(width: f32, (sketch, board): &(Sketch, Board)) -> Vec<Rect> {
        let mut stage = Stage::new("sketch-strip", Shade::Light);
        stage.look.reduce_motion = true;
        let gap = stage.look.theme.spacing.normal;
        let size = Vec2::new(width, height(BUTTON, gap));
        let mut hits = Vec::new();
        stage.run(size, |ui, page| {
            hits.clear();
            let view = StripView {
                look: page.look,
                sketch,
                board,
                area: Rect::from_min_size(Pos2::ZERO, size),
                button: BUTTON,
                from: Pos2::ZERO,
            };
            show(ui, &view, &mut hits);
        });
        hits
    }

    #[test]
    fn every_button_is_in_a_column_of_the_bar_and_inside_it() {
        for width in WIDTHS {
            let hits = buttons(width, &picked());
            assert_eq!(hits.len(), TOOLS.len() + COLORS.len() + 3);
            let step = hits[1].left() - hits[0].left();
            for hit in &hits {
                assert!(hit.left() >= -0.5 && hit.right() <= width + 0.5, "{hit:?}");
                assert!((hit.width() - BUTTON).abs() < 0.5);
                let column = (width - hit.right()) / step;
                assert!((column - column.round()).abs() < 0.05, "{hit:?}");
            }
        }
    }

    #[test]
    fn every_word_of_the_tools_is_translated() {
        for language in languages().iter().skip(1) {
            let missing = missing_in(language.code, || {
                for words in TOOLS.iter().map(|tool| tool.name) {
                    let _ = t(words);
                }
                for (name, _) in COLORS {
                    let _ = t(name);
                }
                buttons(WIDTHS[0], &picked());
            });
            assert!(missing.is_empty(), "{}: {missing:#?}", language.code);
            let same = in_language(language.code, || t("Thickness") == "Thickness");
            assert!(!same, "{} has no words", language.code);
        }
    }
}
