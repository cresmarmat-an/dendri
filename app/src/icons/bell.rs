// A bell that swings on hover or while it rings.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Pos2, Shape};

/// Widest swing to each side, in radians.
const SWING: f32 = 0.24;
/// Where the bell hangs from, on the icon grid.
const HANGS_AT: (f32, f32) = (12.0, 3.5);

pub fn register() -> Icon {
    Icon { id: "bell", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let live = frame.hover.max(frame.active);
    let angle = SWING * live * (frame.time * 9.0).sin();
    let swung = |x: f32, y: f32| -> Pos2 {
        let (dx, dy) = (x - HANGS_AT.0, y - HANGS_AT.1);
        frame.at(
            HANGS_AT.0 + dx * angle.cos() - dy * angle.sin(),
            HANGS_AT.1 + dx * angle.sin() + dy * angle.cos(),
        )
    };
    let outline: Vec<Pos2> = [
        (12.0, 4.5),
        (15.2, 5.8),
        (16.8, 8.8),
        (17.2, 13.0),
        (19.0, 16.8),
        (5.0, 16.8),
        (6.8, 13.0),
        (7.2, 8.8),
        (8.8, 5.8),
    ]
    .into_iter()
    .map(|(x, y)| swung(x, y))
    .collect();
    soft_fill(painter, frame, &outline);
    painter.add(Shape::closed_line(outline, frame.stroke()));
    let clapper = [swung(10.0, 19.4), swung(12.0, 20.4), swung(14.0, 19.4)];
    polyline(painter, &clapper, frame.stroke());
}
