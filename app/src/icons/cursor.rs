// A pointer that taps on hover, sending out a ring from its tip.
use crate::icon::{soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Stroke, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "cursor",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let tap = Vec2::new(0.0, 0.8 * frame.press);
    let arrow = vec![
        frame.at(6.0, 4.5) + tap,
        frame.at(18.0, 13.0) + tap,
        frame.at(12.6, 14.0) + tap,
        frame.at(15.2, 19.5) + tap,
        frame.at(12.8, 20.6) + tap,
        frame.at(10.2, 15.2) + tap,
        frame.at(6.5, 18.6) + tap,
    ];
    soft_fill(painter, frame, &arrow);
    painter.add(Shape::closed_line(arrow, frame.stroke()));
    if frame.hover > 0.01 {
        let phase = (frame.time * 1.4).fract();
        let ring = Stroke::new(
            frame.unit() * 1.2,
            frame.accent.gamma_multiply(frame.hover * (1.0 - phase)),
        );
        painter.circle_stroke(frame.at(6.0, 4.5), (1.0 + 4.0 * phase) * frame.unit(), ring);
    }
}
