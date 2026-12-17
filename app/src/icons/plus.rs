// A plus that turns a quarter on hover.
use std::f32::consts::FRAC_PI_2;

use crate::icon::{polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "plus", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    let turn = FRAC_PI_2 * frame.hover;
    let reach = 6.5 - 0.8 * frame.press;
    for (dx, dy) in [(reach, 0.0), (0.0, reach)] {
        let start = rotate(frame.at(12.0 - dx, 12.0 - dy), center, turn);
        let end = rotate(frame.at(12.0 + dx, 12.0 + dy), center, turn);
        polyline(painter, &[start, end], frame.stroke());
    }
}
