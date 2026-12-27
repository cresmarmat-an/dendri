// A tick for buttons: always there, and it writes itself again on hover.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Pos2};

/// Seconds the tick takes to write itself, and to rest before it does again.
const WRITES: f32 = 0.35;
const RESTS: f32 = 0.9;

pub fn register() -> Icon {
    Icon { id: "tick", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let points = [
        frame.at(5.0, 12.5),
        frame.at(10.0, 17.5),
        frame.at(19.5, 7.0),
    ];
    let written = if frame.hover > 0.01 {
        (frame.time.rem_euclid(WRITES + RESTS) / WRITES).min(1.0)
    } else {
        1.0
    };
    // The short stroke is a third of the way.
    let short = (written * 3.0).min(1.0);
    let long = ((written - 1.0 / 3.0) * 1.5).clamp(0.0, 1.0);
    let mut drawn: Vec<Pos2> = vec![points[0], points[0].lerp(points[1], short)];
    if long > 0.0 {
        drawn.push(points[1].lerp(points[2], long));
    }
    polyline(painter, &drawn, frame.stroke());
}
