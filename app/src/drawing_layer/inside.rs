/*!
    Words in the middle of a drawing: inside a closed shape, as large as fits
    it, or on a note at the middle of a line.
*/

use std::sync::Arc;

use dendri_agent::drawing::{Drawing, Figure};
use egui::{Align, Color32, FontId, Galley, Pos2, Rect};

use super::canvas::{kept_inside, Canvas, NOTE_PADDING};
use super::reveal::{drawn_part, strokes};
use crate::look::{color, contrasting};

/// Shares of a shape's box tried for its words, the roomiest first.
const ROOM: [f32; 5] = [0.88, 0.8, 0.72, 0.64, 0.56];
/// Smallest words inside a shape, in points.
const SMALLEST: f32 = 8.0;
/// How much smaller each try is.
const SHRINK: f32 = 0.88;
/// Words of a numbered step, as a share of its circle.
const STEP_WORDS: f32 = 0.56;
/// A fill at least this strong decides the color of the words on it.
const COVERS: u8 = 140;

impl Canvas<'_> {
    pub(super) fn inside(&self, drawing: &Drawing, opacity: f32) {
        let Figure::Lines(lines) = &drawing.figure else {
            return;
        };
        let largest = lines
            .iter()
            .filter(|line| line.closed)
            .map(|line| -> Vec<Pos2> { line.points.iter().map(|spot| self.spot(*spot)).collect() })
            .max_by(|one, other| area_of(one).total_cmp(&area_of(other)));
        match largest {
            Some(outline) => self.inside_shape(drawing, &outline, opacity),
            None => self.on_line(drawing, opacity),
        }
    }

    fn inside_shape(&self, drawing: &Drawing, outline: &[Pos2], opacity: f32) {
        let around = Rect::from_points(outline);
        let usual = if drawing.counts {
            around.height() * STEP_WORDS
        } else {
            self.defaults.label_size
        };
        let wanted = drawing.style.text_size.unwrap_or(usual);
        let fill = self.fill_of(drawing).filter(|fill| fill.a() >= COVERS);
        let own_fill = drawing.style.fill.is_some();
        let ink = match fill {
            Some(fill) if own_fill => contrasting(fill),
            Some(_) => self.defaults.note_ink,
            None => drawing
                .style
                .color
                .map(color)
                .filter(|line| line.a() > 0)
                .unwrap_or(self.defaults.line),
        };
        let words = self.fitted(&drawing.inside, wanted, ink, outline, around);
        // `Galley` centers its rows around the point it is given.
        let at = Pos2::new(around.center().x, around.center().y - words.size().y / 2.0);
        // On a fill the letters need no edge to be read.
        if fill.is_none() {
            self.halo(at, &words, ink, wanted, opacity);
        }
        self.letters(at, words, ink, opacity);
    }

    /// The words as large as wanted, or smaller until every corner of them is inside the shape.
    fn fitted(
        &self,
        text: &str,
        wanted: f32,
        ink: Color32,
        outline: &[Pos2],
        around: Rect,
    ) -> Arc<Galley> {
        let mut size = wanted;
        loop {
            for share in ROOM {
                let words = self.centered(text, size, ink, around.width() * share);
                let taken = Rect::from_center_size(around.center(), words.size());
                let corners = [
                    taken.left_top(),
                    taken.right_top(),
                    taken.right_bottom(),
                    taken.left_bottom(),
                ];
                if corners.iter().all(|corner| holds(outline, *corner)) {
                    return words;
                }
            }
            if size <= SMALLEST {
                return self.centered(text, SMALLEST.min(wanted), ink, around.width());
            }
            size = (size * SHRINK).max(SMALLEST);
        }
    }

    fn centered(&self, text: &str, size: f32, ink: Color32, width: f32) -> Arc<Galley> {
        let mut job =
            egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), ink, width);
        job.halign = Align::Center;
        self.painter.layout_job(job)
    }

    /// A small note on the middle of the drawn line.
    fn on_line(&self, drawing: &Drawing, opacity: f32) {
        let halfway = drawn_part(&strokes(drawing), 0.5);
        let Some(middle) = halfway.last().and_then(|points| points.last()) else {
            return;
        };
        let size = drawing.style.text_size.unwrap_or(self.defaults.label_size);
        let (ink, behind) = self.text_colors(&drawing.style, false);
        let words = self.galley(&drawing.inside, size, ink);
        let full = words.size() + NOTE_PADDING * size * 2.0;
        let place = Rect::from_center_size(self.spot(*middle), full);
        let place = kept_inside(place, self.painter.clip_rect());
        let taken = words.size();
        let at = place.min + NOTE_PADDING * size;
        self.note(at, taken, words, (ink, behind), size, opacity);
    }
}

/// Twice the size of the surface inside an outline.
fn area_of(outline: &[Pos2]) -> f32 {
    let next = outline.iter().cycle().skip(1);
    outline
        .iter()
        .zip(next)
        .map(|(from, to)| from.x * to.y - to.x * from.y)
        .sum::<f32>()
        .abs()
}

/// Whether `point` is inside an outline.
pub(super) fn holds(outline: &[Pos2], point: Pos2) -> bool {
    let next = outline.iter().cycle().skip(1);
    let crossings = outline
        .iter()
        .zip(next)
        .filter(|(from, to)| {
            (from.y > point.y) != (to.y > point.y)
                && point.x < from.x + (point.y - from.y) / (to.y - from.y) * (to.x - from.x)
        })
        .count();
    crossings % 2 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_inside_or_outside_an_outline() {
        let diamond =
            [(50.0, 0.0), (100.0, 50.0), (50.0, 100.0), (0.0, 50.0)].map(|(x, y)| Pos2::new(x, y));
        assert!(holds(&diamond, Pos2::new(50.0, 50.0)));
        assert!(!holds(&diamond, Pos2::new(10.0, 10.0)));
        assert!(!holds(&diamond, Pos2::new(200.0, 50.0)));
        assert_eq!(area_of(&diamond), 10_000.0);
    }
}
