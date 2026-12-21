// A magnifying glass whose lens catches the light on hover and leans in while a search is typed.
use crate::icon::{polyline, soft_circle, Icon, IconFrame};
use egui::Painter;

pub fn register() -> Icon {
    Icon {
        id: "search",
        paint,
    }
}

/// Lens radius and centre on the 24-unit grid.
const LENS: f32 = 6.6;
const LENS_X: f32 = 10.4;
const LENS_Y: f32 = 10.4;

fn paint(painter: &Painter, frame: &IconFrame) {
    let stroke = frame.stroke();
    // While searching, the glass leans a little toward the text, as if reading it.
    let lean = 0.8 * frame.active;
    let centre = frame.at(LENS_X + lean, LENS_Y + lean * 0.4);
    let radius = LENS * frame.unit();
    soft_circle(painter, frame, centre, radius);
    painter.circle_stroke(centre, radius, stroke);
    let reach = std::f32::consts::FRAC_1_SQRT_2 * LENS;
    polyline(
        painter,
        &[
            frame.at(
                LENS_X + lean + reach + 0.6,
                LENS_Y + lean * 0.4 + reach + 0.6,
            ),
            frame.at(20.4 + lean * 0.5, 20.4),
        ],
        stroke,
    );
    if frame.hover > 0.01 {
        // A glint on the glass that sweeps across while the pointer is over it.
        let sweep = (frame.time * 2.2).sin() * 0.5 + 0.5;
        let start = frame.at(LENS_X + lean - 3.6 + sweep, LENS_Y - 1.2 - sweep);
        let end = frame.at(LENS_X + lean - 1.6 + sweep, LENS_Y - 3.4 - sweep);
        polyline(
            painter,
            &[start, end],
            egui::Stroke::new(stroke.width * 0.8, frame.accent.gamma_multiply(frame.hover)),
        );
    }
}
