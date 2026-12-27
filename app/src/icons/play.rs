// A play sign that grows a little on hover, with sound coming off it while it plays.
use crate::icon::{polyline, soft_fill, Icon, IconFrame};
use egui::{Painter, Shape, Stroke};

pub fn register() -> Icon {
    Icon { id: "play", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let grown = 1.0 + 0.08 * frame.hover - 0.08 * frame.press;
    let point = |x: f32, y: f32| frame.at(12.0 + (x - 12.0) * grown, 12.0 + (y - 12.0) * grown);
    let sign = vec![point(7.5, 5.0), point(18.5, 12.0), point(7.5, 19.0)];
    soft_fill(painter, frame, &sign);
    painter.add(Shape::closed_line(sign, frame.stroke()));
    if frame.active > 0.01 {
        let wave = Stroke::new(
            frame.stroke().width * 0.8,
            frame.accent.gamma_multiply(frame.active),
        );
        let reach = 1.5 * (frame.time * 4.0).sin();
        let edge = [point(21.0, 9.0 - reach), point(21.0, 15.0 + reach)];
        polyline(painter, &edge, wave);
    }
}
