// A microphone; while on, sound waves ripple out from it in time with the clock.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Stroke};

pub fn register() -> Icon {
    Icon { id: "mic", paint }
}

/// Points on the capsule's rounded ends.
const CAP_STEPS: usize = 10;
/// Ripples drawn on each side while listening.
const RIPPLES: usize = 2;

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let lift = 0.8 * frame.hover - 0.6 * frame.press;
    let capsule = capsule(frame, 12.0, 3.5 - lift, 9.5, 6.0);
    soft_fill(painter, frame, &capsule);
    painter.add(Shape::closed_line(capsule, stroke));
    let cradle: Vec<_> = (0..=CAP_STEPS)
        .map(|step| {
            let angle = std::f32::consts::PI * step as f32 / CAP_STEPS as f32;
            frame.at(12.0 - 6.5 * angle.cos(), 11.0 + 6.0 * angle.sin())
        })
        .collect();
    polyline(painter, &cradle, stroke);
    polyline(
        painter,
        &[frame.at(12.0, 17.0), frame.at(12.0, 20.5)],
        stroke,
    );
    if frame.active <= 0.01 {
        return;
    }
    for ripple in 0..RIPPLES {
        let phase = (frame.time * 1.6 + ripple as f32 / RIPPLES as f32).fract();
        let reach = 8.5 + 4.0 * phase;
        let fade = frame.active * (1.0 - phase);
        let wave = Stroke::new(stroke.width * 0.8, frame.accent.gamma_multiply(fade));
        for side in [-1.0, 1.0] {
            let x = 12.0 + side * reach;
            polyline(painter, &[frame.at(x, 6.5), frame.at(x, 11.5)], wave);
        }
    }
}

/// A vertical capsule centered on `x`, from `top` down `height`, `width` wide.
fn capsule(frame: &IconFrame, x: f32, top: f32, height: f32, width: f32) -> Vec<egui::Pos2> {
    let radius = width / 2.0;
    let mut points = Vec::with_capacity(2 * CAP_STEPS + 2);
    for step in 0..=CAP_STEPS {
        let angle = std::f32::consts::PI * (1.0 + step as f32 / CAP_STEPS as f32);
        points.push(frame.at(
            x + radius * angle.cos(),
            top + radius + radius * angle.sin(),
        ));
    }
    for step in 0..=CAP_STEPS {
        let angle = std::f32::consts::PI * step as f32 / CAP_STEPS as f32;
        points.push(frame.at(
            x + radius * angle.cos(),
            top + height - radius + radius * angle.sin(),
        ));
    }
    points
}
