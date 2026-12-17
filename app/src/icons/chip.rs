// A processor chip whose pins light up on hover.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Rect, Stroke};

pub fn register() -> Icon {
    Icon { id: "chip", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    let body = Rect::from_min_max(frame.at(6.5, 6.5), frame.at(17.5, 17.5));
    painter.rect_filled(body, 2.0 * frame.unit(), frame.soft());
    painter.rect_stroke(body, 2.0 * frame.unit(), stroke, egui::StrokeKind::Middle);
    let core = Rect::from_min_max(frame.at(9.8, 9.8), frame.at(14.2, 14.2));
    painter.rect_filled(
        core,
        frame.unit(),
        frame.accent.gamma_multiply(0.35 + 0.65 * frame.hover),
    );
    let pin = Stroke::new(
        stroke.width * 0.85,
        stroke.color.lerp_to_gamma(frame.accent, frame.hover),
    );
    for offset in [9.5, 14.5] {
        polyline(
            painter,
            &[frame.at(offset, 3.0), frame.at(offset, 6.5)],
            pin,
        );
        polyline(
            painter,
            &[frame.at(offset, 17.5), frame.at(offset, 21.0)],
            pin,
        );
        polyline(
            painter,
            &[frame.at(3.0, offset), frame.at(6.5, offset)],
            pin,
        );
        polyline(
            painter,
            &[frame.at(17.5, offset), frame.at(21.0, offset)],
            pin,
        );
    }
}
