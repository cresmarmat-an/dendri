// Rounded square that breathes while a task runs.
use crate::icon::{Icon, IconFrame};
use egui::{Painter, Rect, Vec2};

pub fn register() -> Icon {
    Icon { id: "stop", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let pulse = 1.0 + 0.08 * frame.active * (frame.time * 5.0).sin() - 0.08 * frame.press;
    let half = 4.6 * frame.unit() * pulse;
    let rect = Rect::from_center_size(frame.center(), Vec2::splat(half * 2.0));
    painter.rect_filled(rect, 2.0 * frame.unit(), frame.color);
}
