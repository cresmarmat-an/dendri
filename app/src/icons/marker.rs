// A highlighter with a slanted tip, over the wide line it leaves, which grows on hover.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Stroke, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "marker",
        paint,
    }
}

const BODY: [(f32, f32); 4] = [(14.6, 3.2), (20.4, 9.0), (14.0, 15.4), (8.2, 9.6)];
const TIP: [(f32, f32); 4] = [(8.2, 9.6), (14.0, 15.4), (10.6, 16.6), (6.9, 12.9)];
/// Width of the line it leaves, on the grid, and where it ends at rest and on hover.
const TRAIL: f32 = 3.6;
const TRAIL_ENDS: (f32, f32) = (13.0, 20.0);

fn paint(painter: &Painter, frame: &IconFrame) {
    let live = frame.hover.max(frame.active);
    let end = TRAIL_ENDS.0 + (TRAIL_ENDS.1 - TRAIL_ENDS.0) * live;
    let trail = Stroke::new(
        TRAIL * frame.unit(),
        frame.accent.gamma_multiply(0.35 + 0.35 * live),
    );
    polyline(painter, &[frame.at(4.5, 20.0), frame.at(end, 20.0)], trail);
    let by = Vec2::new(0.8 * frame.hover, 0.7 * frame.press) * frame.unit();
    let points = |shape: [(f32, f32); 4]| shape.map(|(x, y)| frame.at(x, y) + by).to_vec();
    let body = points(BODY);
    soft_fill(painter, frame, &body);
    painter.add(Shape::closed_line(body, frame.stroke()));
    painter.add(Shape::closed_line(points(TIP), frame.stroke()));
}
