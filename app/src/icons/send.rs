// A paper plane that tilts up and leaves a short trail on hover, and dips when pressed.
use crate::icon::{polyline, rotate, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Stroke, Vec2};

pub fn register() -> Icon {
    Icon { id: "send", paint }
}

/// How far the plane tilts up on hover, in radians.
const TILT: f32 = 0.22;

fn paint(painter: &Painter, frame: &IconFrame) {
    let pivot = frame.at(12.0, 12.0);
    let turn = -TILT * frame.hover + 0.12 * frame.press;
    let drift = Vec2::new(1.2, -1.2) * frame.hover * frame.unit();
    let point = |x: f32, y: f32| rotate(frame.at(x, y), pivot, turn) + drift;
    let wing = vec![
        point(3.5, 11.0),
        point(20.5, 4.0),
        point(13.5, 20.5),
        point(11.0, 13.0),
    ];
    soft_fill(painter, frame, &wing);
    let stroke = frame.stroke();
    painter.add(Shape::closed_line(wing, stroke));
    polyline(painter, &[point(11.0, 13.0), point(20.5, 4.0)], stroke);
    if frame.hover > 0.01 {
        let trail = Stroke::new(
            stroke.width * 0.75,
            frame.accent.gamma_multiply(0.6 * frame.hover),
        );
        polyline(painter, &[point(2.0, 17.0), point(5.5, 15.4)], trail);
        polyline(painter, &[point(4.0, 20.5), point(7.0, 19.0)], trail);
    }
}
