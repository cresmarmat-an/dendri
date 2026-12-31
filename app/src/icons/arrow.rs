// An arrow that shoots a little further on hover.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Vec2};

pub fn register() -> Icon {
    Icon { id: "arrow", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let by = Vec2::new(1.2, -1.2) * (frame.hover - 0.6 * frame.press) * frame.unit();
    let tip = frame.at(18.4, 5.6) + by;
    polyline(painter, &[frame.at(5.6, 18.4), tip], frame.stroke());
    let head = [frame.at(9.6, 5.6) + by, tip, frame.at(18.4, 14.4) + by];
    polyline(painter, &head, frame.stroke());
}
