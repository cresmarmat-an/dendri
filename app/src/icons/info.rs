// An "i" in a circle; the dot hops on hover.
use crate::icon::{polyline, soft_circle, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "info", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    soft_circle(painter, frame, frame.center(), 9.0 * frame.unit());
    painter.circle_stroke(frame.center(), 9.0 * frame.unit(), stroke);
    polyline(
        painter,
        &[frame.at(12.0, 11.0), frame.at(12.0, 16.5)],
        stroke,
    );
    let hop = 1.6 * frame.hover * (frame.time * 6.0).sin().abs();
    painter.circle_filled(frame.at(12.0, 7.6 - hop), 1.25 * frame.unit(), stroke.color);
}
