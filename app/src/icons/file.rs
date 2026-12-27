// A page with a folded corner; its lines write themselves on hover.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape};

pub fn register() -> Icon {
    Icon { id: "file", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let outline = vec![
        frame.at(6.0, 3.5),
        frame.at(14.0, 3.5),
        frame.at(18.5, 8.0),
        frame.at(18.5, 20.5),
        frame.at(6.0, 20.5),
    ];
    soft_fill(painter, frame, &outline);
    painter.add(Shape::closed_line(outline, stroke));
    polyline(
        painter,
        &[
            frame.at(14.0, 3.5),
            frame.at(14.0, 8.0),
            frame.at(18.5, 8.0),
        ],
        stroke,
    );
    let written = if frame.hover > 0.01 {
        frame.hover * (0.4 + 0.6 * (frame.time * 0.8).fract())
    } else {
        1.0
    };
    for (y, length) in [(12.5, 6.5), (16.0, 4.5)] {
        polyline(
            painter,
            &[frame.at(9.0, y), frame.at(9.0 + length * written, y)],
            stroke,
        );
    }
}
