// A tick that draws itself in as `active` goes from 0 to 1.
use crate::icon::{polyline, Icon, IconFrame};
use egui::{Painter, Pos2};

pub fn register() -> Icon {
    Icon { id: "check", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let points = [
        frame.at(5.0, 12.5),
        frame.at(10.0, 17.5),
        frame.at(19.5, 7.0),
    ];
    let lengths = [points[0].distance(points[1]), points[1].distance(points[2])];
    let mut remaining = (lengths[0] + lengths[1]) * frame.active.clamp(0.0, 1.0);
    let mut drawn: Vec<Pos2> = vec![points[0]];
    for (index, length) in lengths.iter().enumerate() {
        if remaining <= 0.0 {
            break;
        }
        let t = (remaining / length).min(1.0);
        drawn.push(points[index] + (points[index + 1] - points[index]) * t);
        remaining -= length;
    }
    polyline(painter, &drawn, frame.stroke());
}
