// A clock face; its long hand sweeps round on hover.
use crate::icon::{polyline, soft_circle, Icon, IconFrame};
use egui::Painter;

/// Length of the long hand, in grid units.
const LONG_HAND: f32 = 5.4;

pub fn register() -> Icon {
    Icon { id: "clock", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let radius = 9.0 * frame.unit();
    soft_circle(painter, frame, frame.center(), radius);
    painter.circle_stroke(frame.center(), radius, stroke);
    let turn = std::f32::consts::TAU * frame.hover * (frame.time * 0.5).fract();
    let tip = frame.at(12.0 + LONG_HAND * turn.sin(), 12.0 - LONG_HAND * turn.cos());
    polyline(
        painter,
        &[frame.at(15.6, 13.8), frame.center(), tip],
        stroke,
    );
}
