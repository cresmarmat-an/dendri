// An eraser on its line, which rubs along it on hover and presses down when clicked.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Shape, Stroke, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "eraser",
        paint,
    }
}

/// The eraser's corners on the grid, and where its rubber end meets its sleeve.
const BODY: [(f32, f32); 4] = [(14.2, 3.6), (20.4, 9.8), (11.4, 18.8), (5.2, 12.6)];
const RUBBER: [(f32, f32); 4] = [(9.2, 8.6), (15.4, 14.8), (11.4, 18.8), (5.2, 12.6)];
/// How far it rubs along the line on hover, and sinks on a press.
const RUB: f32 = 1.6;
const SINK: f32 = 0.8;
/// Strokes back and forth in a second while hovered.
const RUBS: f32 = 2.2;

fn paint(painter: &Painter, frame: &IconFrame) {
    let live = frame.hover.max(frame.active);
    let along = (frame.time * RUBS * std::f32::consts::TAU).sin() * RUB * live;
    let by = Vec2::new(along, SINK * frame.press) * frame.unit();
    let corners = |points: [(f32, f32); 4]| points.map(|(x, y)| frame.at(x, y) + by).to_vec();
    painter.add(Shape::convex_polygon(
        corners(RUBBER),
        frame.soft(),
        Stroke::NONE,
    ));
    let mut outline = corners(BODY);
    outline.push(outline[0]);
    polyline(painter, &outline, frame.stroke());
    let [start, end, ..] = RUBBER.map(|(x, y)| frame.at(x, y) + by);
    polyline(painter, &[start, end], frame.stroke());
    polyline(
        painter,
        &[frame.at(5.0, 21.0), frame.at(19.5, 21.0)],
        frame.stroke(),
    );
}
