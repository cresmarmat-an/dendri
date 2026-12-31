// A pen that writes a short line on hover.
use crate::icon::{polyline, rotate, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape};

pub fn register() -> Icon {
    Icon { id: "pen", paint }
}

/// The pen on the grid, its tip last, and where the tip meets the body.
const BODY: [(f32, f32); 5] = [
    (15.6, 4.0),
    (20.0, 8.4),
    (8.6, 19.8),
    (3.8, 20.2),
    (4.2, 15.4),
];
const COLLAR: [(f32, f32); 2] = [(12.9, 6.7), (17.3, 11.1)];
/// How far the pen leans on hover, in radians.
const LEAN: f32 = 0.14;

fn paint(painter: &Painter, frame: &IconFrame) {
    let tip = frame.at(3.8, 20.2);
    let lean = LEAN * frame.hover.max(frame.active) + 0.08 * frame.press;
    let points = |shape: &[(f32, f32)]| {
        shape
            .iter()
            .map(|(x, y)| rotate(frame.at(*x, *y), tip, lean))
            .collect::<Vec<_>>()
    };
    let body = points(&BODY);
    soft_fill(painter, frame, &body);
    painter.add(Shape::closed_line(body, frame.stroke()));
    polyline(painter, &points(&COLLAR), frame.stroke());
    if frame.hover > 0.01 {
        let end = frame.at(3.8 + 15.0 * frame.hover, 21.4);
        polyline(
            painter,
            &[frame.at(8.0_f32.min(3.8 + 15.0 * frame.hover), 21.4), end],
            frame.stroke(),
        );
    }
}
