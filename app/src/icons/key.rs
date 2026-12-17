// A key that turns as if unlocking when hovered.
use crate::icon::{polyline, rotate, soft_circle, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "key", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let pivot = frame.at(8.0, 12.0);
    let turn = -0.45 * frame.hover;
    let point = |x: f32, y: f32| rotate(frame.at(x, y), pivot, turn);
    soft_circle(painter, frame, pivot, 4.0 * frame.unit());
    painter.circle_stroke(pivot, 4.0 * frame.unit(), stroke);
    polyline(painter, &[point(12.0, 12.0), point(20.5, 12.0)], stroke);
    polyline(painter, &[point(17.0, 12.0), point(17.0, 15.0)], stroke);
    polyline(painter, &[point(20.5, 12.0), point(20.5, 14.5)], stroke);
    painter.circle_filled(
        pivot,
        1.2 * frame.unit(),
        frame.accent.gamma_multiply(frame.hover),
    );
}
