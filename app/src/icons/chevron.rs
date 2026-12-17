// Down chevron that flips when its menu is open.
use std::f32::consts::PI;

use crate::icon::{polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon {
        id: "chevron",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    let turn = PI * frame.active;
    let drop = 1.2 * frame.hover * (1.0 - frame.active);
    let points = [
        frame.at(7.0, 10.0 + drop),
        frame.at(12.0, 15.0 + drop),
        frame.at(17.0, 10.0 + drop),
    ];
    let points: Vec<_> = points
        .iter()
        .map(|point| rotate(*point, center, turn))
        .collect();
    polyline(painter, &points, frame.stroke());
}
