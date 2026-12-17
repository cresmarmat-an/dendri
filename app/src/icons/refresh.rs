// A circular arrow that half-turns on hover and spins while loading.
use std::f32::consts::{PI, TAU};

use crate::icon::{arc, polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon {
        id: "refresh",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    let turn = PI * frame.hover + TAU * frame.active * (frame.time * 0.9).fract();
    let start = -PI * 0.35 + turn;
    let sweep = PI * 1.6;
    let points = arc(center, 7.5 * frame.unit(), start, sweep, 28);
    polyline(painter, &points, frame.stroke());
    let tip = *points.last().unwrap_or(&center);
    let barb = 3.2 * frame.unit();
    let along = start + sweep;
    let back = egui::Vec2::angled(along - PI / 2.0) * barb;
    let heads = [rotate(tip - back, tip, 0.6), rotate(tip - back, tip, -0.6)];
    polyline(painter, &[heads[0], tip, heads[1]], frame.stroke());
}
