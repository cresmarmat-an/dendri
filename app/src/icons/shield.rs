// A shield whose check mark draws in on hover or while active.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape};

pub fn register() -> Icon {
    Icon {
        id: "shield",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let outline = vec![
        frame.at(12.0, 3.0),
        frame.at(19.5, 6.0),
        frame.at(19.0, 13.0),
        frame.at(12.0, 21.0),
        frame.at(5.0, 13.0),
        frame.at(4.5, 6.0),
    ];
    soft_fill(painter, frame, &outline);
    painter.add(Shape::closed_line(outline, frame.stroke()));
    let progress = frame.hover.max(frame.active);
    if progress <= 0.01 {
        return;
    }
    let start = frame.at(8.5, 12.0);
    let middle = frame.at(11.0, 14.5);
    let end = frame.at(15.8, 9.3);
    let tip = if progress < 0.4 {
        vec![start, start + (middle - start) * (progress / 0.4)]
    } else {
        vec![
            start,
            middle,
            middle + (end - middle) * ((progress - 0.4) / 0.6),
        ]
    };
    let mut stroke = frame.stroke();
    stroke.color = frame.accent;
    polyline(painter, &tip, stroke);
}
