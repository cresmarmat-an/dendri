// A straight line that stretches on hover.
use crate::icon::{polyline, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "line", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let reach = 6.6 + 1.2 * frame.hover - 0.8 * frame.press;
    let ends = [
        frame.at(12.0 - reach, 12.0 + reach),
        frame.at(12.0 + reach, 12.0 - reach),
    ];
    polyline(painter, &ends, frame.stroke());
    for end in ends {
        painter.circle_filled(end, 1.7 * frame.unit(), frame.color);
    }
}
