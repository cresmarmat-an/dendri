// A triangle that rises on hover.
use crate::icon::{soft_fill, Icon, IconFrame};
use egui::{Painter, Shape};

pub fn register() -> Icon {
    Icon {
        id: "triangle",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let rise = 1.2 * frame.hover - 0.8 * frame.press;
    let outline = vec![
        frame.at(12.0, 5.0 - rise),
        frame.at(20.0, 18.6),
        frame.at(4.0, 18.6),
    ];
    soft_fill(painter, frame, &outline);
    painter.add(Shape::closed_line(outline, frame.stroke()));
}
