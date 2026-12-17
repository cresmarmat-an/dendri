// Arrow that lifts on hover and leaves a short fading trail.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Stroke};

pub fn register() -> Icon {
    Icon { id: "send", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let lift = 2.2 * frame.hover - 1.2 * frame.press;
    let stroke = frame.stroke();
    let top = 6.0 - lift;
    polyline(
        painter,
        &[frame.at(12.0, 18.5 - lift), frame.at(12.0, top)],
        stroke,
    );
    polyline(
        painter,
        &[
            frame.at(6.8, top + 5.2),
            frame.at(12.0, top),
            frame.at(17.2, top + 5.2),
        ],
        stroke,
    );
    if frame.hover > 0.01 {
        let trail = Stroke::new(
            stroke.width * 0.7,
            stroke.color.gamma_multiply(0.45 * frame.hover),
        );
        polyline(
            painter,
            &[frame.at(12.0, 20.0), frame.at(12.0, 21.5)],
            trail,
        );
    }
}
