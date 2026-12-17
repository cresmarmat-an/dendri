// Three sliders whose knobs slide to new spots on hover.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Stroke};

pub fn register() -> Icon {
    Icon {
        id: "sliders",
        paint,
    }
}

const ROWS: [(f32, f32, f32); 3] = [(5.5, 15.0, -5.0), (12.0, 8.0, 6.0), (18.5, 14.0, -4.0)];

/// Knob radius in grid units.
const KNOB: f32 = 2.3;

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let track = Stroke::new(stroke.width * 0.75, stroke.color.gamma_multiply(0.6));
    for (y, x, travel) in ROWS {
        let knob_x = x + travel * frame.hover;
        // The track stops at the knob's rim so the hollow knob reads as a ring.
        let gap = KNOB + 0.8;
        polyline(
            painter,
            &[frame.at(3.0, y), frame.at(knob_x - gap, y)],
            track,
        );
        polyline(
            painter,
            &[frame.at(knob_x + gap, y), frame.at(21.0, y)],
            track,
        );
        let center = frame.at(knob_x, y);
        let radius = KNOB * frame.unit();
        painter.circle_filled(center, radius, frame.accent.gamma_multiply(frame.hover));
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(stroke.width * 0.9, stroke.color),
        );
    }
}
