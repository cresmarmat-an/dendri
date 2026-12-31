// An arrow bent back, which swings further round on hover.
use std::f32::consts::{FRAC_PI_2, PI};

use crate::icon::{arc, polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "undo", paint }
}

/// Extra turn on hover and on press, in radians.
const HOVER_TURN: f32 = 0.35;
const PRESS_TURN: f32 = 0.3;
const RADIUS: f32 = 5.0;
const STEPS: usize = 16;

fn paint(painter: &Painter, frame: &IconFrame) {
    let pivot = frame.at(12.0, 13.0);
    let turn = -HOVER_TURN * frame.hover - PRESS_TURN * frame.press;
    let at = |x: f32, y: f32| rotate(frame.at(x, y), pivot, turn);
    let mut path = vec![at(5.0, 9.0), at(14.5, 9.0)];
    path.extend(
        arc(
            frame.at(14.5, 14.0),
            RADIUS * frame.unit(),
            -FRAC_PI_2,
            PI,
            STEPS,
        )
        .into_iter()
        .map(|point| rotate(point, pivot, turn)),
    );
    path.push(at(9.0, 19.0));
    polyline(painter, &path, frame.stroke());
    let head = [at(8.8, 5.0), at(4.8, 9.0), at(8.8, 13.0)];
    polyline(painter, &head, frame.stroke());
}
