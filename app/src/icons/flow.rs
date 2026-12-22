// Three steps joined in order, for saved workflows; the steps light up one after another on hover.
use crate::icon::{polyline, soft_circle, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "flow", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let unit = frame.unit();
    let steps = [
        frame.at(6.0, 6.0),
        frame.at(18.0, 12.0),
        frame.at(6.0, 18.0),
    ];
    polyline(painter, &[steps[0], steps[1], steps[2]], stroke);
    let lit = (frame.time * 2.0).floor() as usize % steps.len();
    for (index, step) in steps.iter().enumerate() {
        soft_circle(painter, frame, *step, 3.0 * unit);
        painter.circle_stroke(*step, 3.0 * unit, stroke);
        let glow = if index == lit { frame.hover } else { 0.0 };
        painter.circle_filled(*step, 1.3 * unit, frame.accent.gamma_multiply(glow));
    }
}
