// A box with round corners that opens up on hover.
use crate::icon::{Icon, IconFrame};
use egui::{Painter, Rect, StrokeKind, Vec2};

pub fn register() -> Icon {
    Icon {
        id: "square",
        paint,
    }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let unit = frame.unit();
    let grow = 0.8 * frame.hover - 0.6 * frame.press;
    let size = Vec2::new(15.4 + grow, 13.4 + grow) * unit;
    let rect = Rect::from_center_size(frame.center(), size);
    let corner = 3.0 * unit;
    painter.rect_filled(rect, corner, frame.soft());
    painter.rect_stroke(rect, corner, frame.stroke(), StrokeKind::Middle);
}
