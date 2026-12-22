// A heartbeat line in a round frame, for checking Dendri's health; a spark runs the line on hover.
use crate::icon::{polyline, soft_circle, Icon, IconFrame};
use egui::{Painter, Pos2};

pub fn register() -> Icon {
    Icon { id: "pulse", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let unit = frame.unit();
    let center = frame.at(12.0, 12.0);
    soft_circle(painter, frame, center, 9.0 * unit);
    painter.circle_stroke(center, 9.0 * unit, stroke);
    let line = [
        frame.at(5.0, 12.5),
        frame.at(8.5, 12.5),
        frame.at(10.5, 8.0),
        frame.at(13.5, 16.5),
        frame.at(15.5, 12.5),
        frame.at(19.0, 12.5),
    ];
    polyline(painter, &line, stroke);
    if frame.hover > 0.01 {
        let spark = along(&line, (frame.time * 0.8).fract());
        painter.circle_filled(spark, 1.4 * unit, frame.accent.gamma_multiply(frame.hover));
    }
}

/// The point `share` of the way along `points`, by length.
fn along(points: &[Pos2], share: f32) -> Pos2 {
    let total: f32 = points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum();
    let mut left = total * share.clamp(0.0, 1.0);
    for pair in points.windows(2) {
        let length = pair[0].distance(pair[1]);
        if left <= length && length > 0.0 {
            return pair[0] + (pair[1] - pair[0]) * (left / length);
        }
        left -= length;
    }
    points.last().copied().unwrap_or_default()
}
