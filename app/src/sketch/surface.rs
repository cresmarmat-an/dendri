/*!
    The part of drawing that happens on a display: takes the pointer while it is
    over the drawing layer, and draws what helps the user along, such as the line
    under way and the boxes around what the eraser picked.
*/

use std::sync::Arc;
use std::time::Instant;

use dendri_agent::drawing::{Area, Board, Spot};
use egui::{
    Color32, Context, CornerRadius, CursorIcon, Event, PointerButton, Pos2, Rect, Shape, Stroke,
    StrokeKind,
};

use super::tools::Act;
use super::{Sketch, REACH};
use crate::drawing_layer::canvas::{Canvas, Item, Textures};

/// Width of the frame around a display that is being drawn on, in points.
const FRAME: f32 = 3.0;
/// Space between a picked drawing and the box around it, in points.
const AROUND: f32 = 6.0;
/// Rounding of that box.
const CORNER: u8 = 6;
/// Line and dashes of the boxes, in points.
const LINE: f32 = 2.0;
const DASH: f32 = 6.0;
const GAP: f32 = 4.0;
/// How much of the guide color fills the boxes.
const TINT: f32 = 0.12;
/// Strength of the box around a drawing the eraser is only over.
const FAINT: f32 = 0.55;

/** Hands the pointer over this window to `sketch`, and says whether anything
changed that other windows show. `place` turns points into screen pixels. */
pub fn take_pointer(
    ctx: &Context,
    sketch: &Sketch,
    board: &Board,
    place: impl Fn(Pos2) -> Spot,
) -> bool {
    let scale = ctx.pixels_per_point();
    let before = sketch.version();
    let twice = ctx.input(|input| input.pointer.button_double_clicked(PointerButton::Primary));
    let mut let_go = false;
    ctx.input(|input| {
        // Every event rather than the last position, so a quick curve keeps its shape.
        for event in &input.events {
            match event {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    ..
                } => sketch.press(place(*pos), scale),
                Event::PointerMoved(pos) => {
                    sketch.pull(place(*pos));
                }
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                } => {
                    sketch.let_go(board, twice, Instant::now());
                    let_go = true;
                }
                _ => {}
            }
        }
        // A release that never came, such as when Windows asked for a password meanwhile.
        if sketch.is_held() && !input.pointer.primary_down() {
            sketch.let_go(board, false, Instant::now());
        }
    });
    let erases = sketch.tool().act == Act::Erase;
    ctx.set_cursor_icon(if erases {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Crosshair
    });
    let_go && sketch.version() != before
}

/** Draws the frame, what the user is drawing and what the eraser is on, in the
color `guide`. `shown` is what the layer has painted already. */
pub fn guides(
    ctx: &Context,
    canvas: &Canvas<'_>,
    sketch: &Sketch,
    board: &Board,
    shown: &[Item],
    guide: Color32,
) {
    let painter = canvas.painter;
    painter.rect_stroke(
        ctx.viewport_rect(),
        CornerRadius::ZERO,
        Stroke::new(FRAME, guide),
        StrokeKind::Inside,
    );
    // One just finished shows from here until the layer gets it, so it never blinks.
    let finished = board
        .users_marks()
        .into_iter()
        .filter(|mark| shown.iter().all(|item| item.drawing.id != mark.id));
    for drawing in finished.chain(sketch.under_way().map(Arc::new)) {
        let whole = Item {
            drawing,
            progress: 1.0,
            opacity: 1.0,
            pulse: None,
        };
        canvas.item(&whole, &mut Textures::default());
    }
    if sketch.tool().act != Act::Erase {
        return;
    }
    let boxed = |area: Area, strength: f32| {
        let [left, top, right, bottom] = area;
        let rect = Rect::from_min_max(canvas.spot([left, top]), canvas.spot([right, bottom]));
        let tint = guide.gamma_multiply(strength);
        painter.rect_filled(rect, CORNER, tint.gamma_multiply(TINT));
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
            rect.left_top(),
        ];
        painter.extend(Shape::dashed_line(
            &corners,
            Stroke::new(LINE, tint),
            DASH,
            GAP,
        ));
    };
    let space = AROUND * canvas.pixels_per_point;
    let around = |id: u64| {
        let [left, top, right, bottom] = board.area_of(id)?;
        Some([left - space, top - space, right + space, bottom + space])
    };
    let picked = sketch.picked();
    for area in picked.iter().filter_map(|id| around(*id)) {
        boxed(area, 1.0);
    }
    if let Some(area) = sketch.picking() {
        boxed(area, 1.0);
        return;
    }
    let under = ctx
        .pointer_hover_pos()
        .and_then(|pos| board.pick_at(canvas.pixels(pos), REACH * canvas.pixels_per_point))
        .filter(|id| !picked.contains(id));
    if let Some(area) = under.and_then(around) {
        boxed(area, FAINT);
    }
}
