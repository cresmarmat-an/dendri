// A four-point star that twirls on hover, with a smaller one that twinkles.
use std::f32::consts::FRAC_PI_4;

use crate::icon::{rotate, soft_fill, Icon, IconFrame};
use egui::{Painter, Pos2, Shape};

pub fn register() -> Icon {
    Icon {
        id: "sparkle",
        paint,
    }
}

fn star(frame: &IconFrame, center: Pos2, outer: f32, inner: f32, turn: f32) -> Vec<Pos2> {
    (0..8)
        .map(|index| {
            let reach = if index % 2 == 0 { outer } else { inner } * frame.unit();
            let angle = FRAC_PI_4 * index as f32 - std::f32::consts::FRAC_PI_2;
            rotate(center + egui::Vec2::angled(angle) * reach, center, turn)
        })
        .collect()
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let turn = frame.hover * FRAC_PI_4;
    let grow = 1.0 + 0.12 * frame.hover - 0.1 * frame.press;
    let main = star(frame, frame.at(10.5, 13.0), 8.0 * grow, 2.4 * grow, turn);
    soft_fill(painter, frame, &main);
    painter.add(Shape::closed_line(main, frame.stroke()));
    let twinkle = 0.75 + 0.25 * (frame.time * 3.0).sin() * frame.hover;
    let small = star(
        frame,
        frame.at(18.5, 6.0),
        3.4 * twinkle,
        1.0 * twinkle,
        -turn,
    );
    painter.add(Shape::convex_polygon(
        small,
        frame.accent,
        egui::Stroke::NONE,
    ));
}
