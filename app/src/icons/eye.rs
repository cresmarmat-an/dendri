// An eye that blinks now and then and follows the clock while Dendri is looking.
use crate::icon::{soft_fill, Icon, IconFrame};
use egui::{Painter, Shape};

pub fn register() -> Icon {
    Icon { id: "eye", paint }
}

/// Seconds between blinks, and how long one lasts.
const BLINK_EVERY: f32 = 3.2;
const BLINK_FOR: f32 = 0.18;
/// Points along each lid.
const LID_STEPS: usize = 12;

fn paint(painter: &Painter, frame: &IconFrame) {
    let into_cycle = frame.time.rem_euclid(BLINK_EVERY);
    let blink = if into_cycle < BLINK_FOR {
        1.0 - (into_cycle / BLINK_FOR * std::f32::consts::PI).sin()
    } else {
        1.0
    };
    let open = (0.25 + 0.75 * blink) * (1.0 + 0.1 * frame.hover);
    let mut outline = Vec::with_capacity(2 * LID_STEPS + 2);
    for step in 0..=LID_STEPS {
        let t = step as f32 / LID_STEPS as f32;
        let x = 3.0 + 18.0 * t;
        let bulge = (t * std::f32::consts::PI).sin();
        outline.push(frame.at(x, 12.0 - 6.5 * open * bulge));
    }
    for step in (1..LID_STEPS).rev() {
        let t = step as f32 / LID_STEPS as f32;
        let x = 3.0 + 18.0 * t;
        let bulge = (t * std::f32::consts::PI).sin();
        outline.push(frame.at(x, 12.0 + 6.5 * open * bulge));
    }
    soft_fill(painter, frame, &outline);
    painter.add(Shape::closed_line(outline, frame.stroke()));
    let glance = 1.6 * frame.active * (frame.time * 0.9).sin();
    let iris = frame.at(12.0 + glance, 12.0);
    painter.circle_filled(iris, 3.0 * frame.unit() * open.min(1.0), frame.color);
    painter.circle_filled(
        iris + egui::Vec2::new(-0.9, -0.9) * frame.unit(),
        0.9 * frame.unit(),
        frame.accent.gamma_multiply(0.8),
    );
}
