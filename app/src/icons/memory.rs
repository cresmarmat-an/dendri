// A notebook with a ribbon bookmark; the cover lifts and the ribbon sways on hover.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "memory",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let unit = frame.unit();
    let lift = Vec2::new(0.0, -0.8 * frame.hover * unit);
    let point = |x: f32, y: f32| frame.at(x, y) + lift;
    let cover = vec![
        point(6.0, 3.5),
        point(18.5, 3.5),
        point(18.5, 20.5),
        point(6.0, 20.5),
    ];
    soft_fill(painter, frame, &cover);
    let stroke = frame.stroke();
    painter.add(Shape::closed_line(cover, stroke));
    // The spine, a little in from the left edge.
    polyline(painter, &[point(9.0, 3.5), point(9.0, 20.5)], stroke);
    let line = egui::Stroke::new(stroke.width * 0.8, stroke.color);
    polyline(painter, &[point(11.5, 8.5), point(13.8, 8.5)], line);
    polyline(painter, &[point(11.5, 12.0), point(13.0, 12.0)], line);
    let sway = 0.6 * frame.hover * (frame.time * 4.0).sin() * unit;
    let tail = Vec2::new(sway, 0.0);
    // The ribbon's notched end is concave, so it is drawn as three convex pieces.
    let pieces = [
        vec![
            point(15.0, 3.5),
            point(17.0, 3.5),
            point(17.0, 21.8) + tail,
            point(15.0, 21.8) + tail,
        ],
        vec![
            point(15.0, 21.8) + tail,
            point(16.0, 21.8) + tail,
            point(15.0, 23.0) + tail,
        ],
        vec![
            point(16.0, 21.8) + tail,
            point(17.0, 21.8) + tail,
            point(17.0, 23.0) + tail,
        ],
    ];
    for piece in pieces {
        painter.add(Shape::convex_polygon(
            piece,
            frame.accent,
            egui::Stroke::NONE,
        ));
    }
}
