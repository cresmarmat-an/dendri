// A bin whose lid lifts and tilts on hover.
use crate::icon::{polyline, rotate, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon { id: "trash", paint }
}

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    polyline(
        painter,
        &[
            frame.at(6.5, 8.5),
            frame.at(7.5, 20.0),
            frame.at(16.5, 20.0),
            frame.at(17.5, 8.5),
        ],
        stroke,
    );
    polyline(
        painter,
        &[frame.at(10.5, 11.5), frame.at(10.5, 17.0)],
        stroke,
    );
    polyline(
        painter,
        &[frame.at(13.5, 11.5), frame.at(13.5, 17.0)],
        stroke,
    );
    let hinge = frame.at(19.0, 6.0);
    let lift = egui::Vec2::new(0.0, -1.8 * frame.hover * frame.unit());
    let tilt = -0.35 * frame.hover;
    let lid =
        [frame.at(5.0, 6.0), frame.at(19.0, 6.0)].map(|point| rotate(point, hinge, tilt) + lift);
    polyline(painter, &lid, stroke);
    let handle = [
        frame.at(10.0, 6.0),
        frame.at(10.5, 4.0),
        frame.at(13.5, 4.0),
        frame.at(14.0, 6.0),
    ]
    .map(|point| rotate(point, hinge, tilt) + lift);
    polyline(painter, &handle, stroke);
}
