// A cross that turns a quarter on hover.
use std::f32::consts::FRAC_PI_2;

use crate::icon::{polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "close", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    let turn = FRAC_PI_2 * frame.hover;
    let size = 5.5 - 0.8 * frame.press;
    let ends = [(-size, -size, size, size), (size, -size, -size, size)];
    for (x1, y1, x2, y2) in ends {
        let start = rotate(frame.at(12.0 + x1, 12.0 + y1), center, turn);
        let end = rotate(frame.at(12.0 + x2, 12.0 + y2), center, turn);
        polyline(painter, &[start, end], frame.stroke());
    }
}
