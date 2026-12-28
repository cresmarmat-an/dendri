/*!
    What Dendri's own windows share: the sky behind them, the bar at the top
    with the mascot and Close, and a size that fits the screen.
*/

use dendri_core::i18n::t;
use dendri_mascot::{Mood, Point, Pose};
use egui::{Pos2, Rect, Sense, Ui, UiBuilder, Vec2, ViewportCommand};

use crate::fonts;
use crate::look::{color, Look};
use crate::paint;
use crate::widgets::{self, Tone};

/// Height of the bar at the top.
pub const TITLE_HEIGHT: f32 = 52.0;
/// Room kept free around a window for the taskbar and screen edges.
pub const SCREEN_MARGIN: f32 = 56.0;

/// Fills the window with the sky, which drifts unless motion is reduced.
pub fn backdrop(ui: &Ui, look: &Look) {
    let full = ui.max_rect();
    let corner = look.theme.radius.window;
    let painter = ui.painter().clone();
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
        look.clock(ui.ctx()),
    );
    if !look.reduce_motion {
        // Repaint every frame so the display's refresh paces the drift.
        ui.ctx().request_repaint();
    }
}

/** The bar at the top: drag it to move the window. Returns whether Close was
pressed. `title` is shown as is. */
pub fn title_bar(ui: &mut Ui, look: &Look, rect: Rect, title: &str) -> bool {
    let drag = ui.interact(
        rect,
        ui.scope_id().with("title-drag"),
        Sense::click_and_drag(),
    );
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let padding = look.theme.spacing.window_padding;
    let mascot = Rect::from_center_size(
        Pos2::new(rect.left() + padding + 16.0, rect.center().y),
        Vec2::splat(34.0),
    );
    paint_mascot(ui, look, mascot);
    ui.painter().text(
        Pos2::new(mascot.right() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::new(look.theme.type_scale.title, fonts::heading()),
        look.ink(),
    );
    let close_area = Rect::from_center_size(
        Pos2::new(rect.right() - padding - 14.0, rect.center().y),
        Vec2::splat(32.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(close_area), |ui| {
        widgets::icon_button(ui, look, "close", 30.0, Tone::Ghost, false)
    })
    .inner
    .on_hover_text(t("Close"))
    .clicked()
}

/// Dendri at rest, looking a little to the right.
pub fn paint_mascot(ui: &Ui, look: &Look, rect: Rect) {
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
    paint::mascot(ui.painter(), rect, &dendri_mascot::draw(&pose, &palette));
}

/** A window's size on a screen of `screen` points: the `full` size where it
fits, smaller on a laptop at 150% scale so nothing runs past the screen or
under the taskbar, and never under `least`. An unknown screen size keeps the
full size. */
pub fn fitted(full: Vec2, least: Vec2, screen: Vec2) -> Vec2 {
    if screen.x <= 0.0 || screen.y <= 0.0 {
        return full;
    }
    (screen - Vec2::splat(SCREEN_MARGIN))
        .min(full)
        .max(least)
        .round()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Vec2 = Vec2::new(880.0, 600.0);
    const LEAST: Vec2 = Vec2::new(620.0, 420.0);

    #[test]
    fn a_window_fits_a_scaled_laptop_screen() {
        // A 1366 by 768 screen at 150% scale is about 911 by 512 points.
        let laptop = fitted(FULL, LEAST, Vec2::new(911.0, 512.0));
        assert_eq!(laptop, Vec2::new(911.0, 512.0) - Vec2::splat(SCREEN_MARGIN));
        // A 1920 by 1080 screen at 200% only needs the height trimmed.
        let tall = fitted(FULL, LEAST, Vec2::new(960.0, 540.0));
        assert_eq!(tall, Vec2::new(FULL.x, 540.0 - SCREEN_MARGIN));
        // Never smaller than the pages can lay out in, even on a tiny screen.
        assert_eq!(fitted(FULL, LEAST, Vec2::new(500.0, 300.0)), LEAST);
        assert_eq!(fitted(FULL, LEAST, Vec2::new(2560.0, 1440.0)), FULL);
        assert_eq!(fitted(FULL, LEAST, Vec2::ZERO), FULL);
    }
}
