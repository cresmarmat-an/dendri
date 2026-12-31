// A circle drawn round again on hover.
use std::f32::consts::{FRAC_PI_2, TAU};

use crate::icon::{arc, polyline, soft_circle, Icon, IconFrame};
use egui::{Painter, Stroke};

pub fn register() -> Icon {
    Icon {
        id: "circle",
        paint,
    }
}

const STEPS: usize = 32;

fn paint(painter: &Painter, frame: &IconFrame) {
    let radius = (7.6 - 0.5 * frame.press) * frame.unit();
    soft_circle(painter, frame, frame.center(), radius);
    painter.circle_stroke(frame.center(), radius, frame.stroke());
    if frame.hover > 0.01 {
        let path = arc(
            frame.center(),
            radius,
            -FRAC_PI_2,
            TAU * frame.hover.min(0.98),
            STEPS,
        );
        let stroke = Stroke::new(frame.stroke().width, frame.accent);
        polyline(painter, &path, stroke);
    }
}
