/*!
    Two arcs chasing each other round a circle, each ending in a solid arrowhead.
    Hover eases it a little way round, a press pushes it further, and while
    something loads it spins without a jump: the shape repeats every half turn,
    so the spin wraps there.
*/
use std::f32::consts::{FRAC_PI_2, PI};

use crate::icon::{arc, polyline, Icon, IconFrame};
use egui::{Painter, Pos2, Shape, Stroke, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "refresh",
        paint,
    }
}

/// Arc radius on the 24-unit grid.
const RADIUS: f32 = 7.0;
/// How much of each half circle the arc covers; the rest is the gap before the next arrowhead.
const ARC_SHARE: f32 = 0.74;
/// Arrowhead length and half width on the grid.
const HEAD_LENGTH: f32 = 3.8;
const HEAD_HALF_WIDTH: f32 = 2.8;
/// Where each arc starts, a little before the top so the heads sit at the sides.
const START: f32 = -PI * 0.42;
/// Extra turn on hover and on press, in radians.
const HOVER_TURN: f32 = PI / 6.0;
const PRESS_TURN: f32 = PI / 3.0;
/// Half turns per second while something loads.
const SPIN_RATE: f32 = 1.6;
const ARC_STEPS: usize = 18;

fn paint(painter: &Painter, frame: &IconFrame) {
    let center = frame.center();
    let unit = frame.unit();
    let spin = PI * (frame.time * SPIN_RATE).fract() * frame.active;
    let turn = START + HOVER_TURN * frame.hover + PRESS_TURN * frame.press + spin;
    let stroke = frame.stroke();
    for half in 0..2 {
        let start = turn + PI * half as f32;
        arrow(painter, center, start, unit, stroke);
    }
}

/// One arc from `start`, clockwise, with its arrowhead at the far end.
fn arrow(painter: &Painter, center: Pos2, start: f32, unit: f32, stroke: Stroke) {
    let radius = RADIUS * unit;
    let head_length = HEAD_LENGTH * unit;
    let end = start + PI * ARC_SHARE;
    // The line stops inside the arrowhead, so its round end never pokes out.
    let line_end = end - head_length * 0.35 / radius;
    let points = arc(center, radius, start, line_end - start, ARC_STEPS);
    polyline(painter, &points, stroke);

    let at_end = center + Vec2::angled(end) * radius;
    // Angles grow clockwise on screen, so this is the direction of travel.
    let ahead = Vec2::angled(end + FRAC_PI_2);
    let outward = Vec2::angled(end);
    let tip = at_end + ahead * head_length * 0.55;
    let base = at_end - ahead * head_length * 0.45;
    let half_width = HEAD_HALF_WIDTH * unit;
    let head = vec![
        tip,
        base + outward * half_width,
        base - outward * half_width,
    ];
    painter.add(Shape::convex_polygon(head, stroke.color, Stroke::NONE));
}
