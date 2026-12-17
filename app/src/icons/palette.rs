// A paint palette whose color dots orbit while hovered.
use std::f32::consts::TAU;

use crate::icon::{soft_circle, Icon, IconFrame};
use egui::{Painter, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "palette",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    soft_circle(painter, frame, center, 8.5 * frame.unit());
    painter.circle_stroke(center, 8.5 * frame.unit(), frame.stroke());
    let spin = frame.hover * frame.time * 1.6;
    for index in 0..3 {
        let angle = TAU * index as f32 / 3.0 - 1.9 + spin;
        let dot = center + Vec2::angled(angle) * 4.6 * frame.unit();
        let shade = if index == 0 {
            frame.accent
        } else {
            frame.color.gamma_multiply(0.55 + 0.2 * index as f32)
        };
        painter.circle_filled(dot, 1.7 * frame.unit() * (1.0 + 0.25 * frame.hover), shade);
    }
}
