// Two stacked sheets that fan apart on hover.
use crate::icon::{Icon, IconFrame};
use egui::{Painter, Rect, Vec2};

pub fn register() -> Icon {
    Icon { id: "copy", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let spread = 1.2 * frame.hover * frame.unit();
    let corner = 2.0 * frame.unit();
    let back = Rect::from_min_max(frame.at(4.5, 4.5), frame.at(15.0, 15.0))
        .translate(Vec2::splat(-spread));
    let front =
        Rect::from_min_max(frame.at(9.0, 9.0), frame.at(19.5, 19.5)).translate(Vec2::splat(spread));
    painter.rect_stroke(back, corner, frame.stroke(), egui::StrokeKind::Middle);
    painter.rect_filled(
        front,
        corner,
        frame.accent.gamma_multiply(0.12 + 0.2 * frame.hover),
    );
    painter.rect_stroke(front, corner, frame.stroke(), egui::StrokeKind::Middle);
}
