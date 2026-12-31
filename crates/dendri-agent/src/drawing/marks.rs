/*!
    Paints what the user drew into the picture Dendri is given of the screen.
    Dendri's windows are left out of screenshots, the drawings with them, so
    without this a circle around something would never be seen.
*/

use dendri_core::Rgba;
use image::RgbaImage;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform,
};

use super::{Drawing, Figure, Line, Spot, HEAD, HEAD_SPREAD, USUAL_LINE};

/// Thinnest a line gets in a picture smaller than the screen, in its pixels, so it is still seen.
const THINNEST: f32 = 2.0;
/// The color of a mark that names none.
const USUAL_COLOR: Rgba = Rgba::new(255, 0, 0, 255);

/// Where the picture was taken: its top left corner on the screen and its screen pixels per pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub corner: Spot,
    pub ratio: f32,
}

impl View {
    fn place(self, [x, y]: Spot) -> Spot {
        let ratio = self.ratio.max(f32::EPSILON);
        [(x - self.corner[0]) / ratio, (y - self.corner[1]) / ratio]
    }
}

/// Paints the lines of `drawings` over `picture`, where they are on the screen.
pub fn paint<'a>(
    picture: &mut RgbaImage,
    drawings: impl IntoIterator<Item = &'a Drawing>,
    view: View,
) {
    let (width, height) = picture.dimensions();
    let Some(mut canvas) = PixmapMut::from_bytes(picture, width, height) else {
        tracing::warn!(
            width,
            height,
            "could not paint the user's drawings into the picture"
        );
        return;
    };
    for drawing in drawings {
        mark(&mut canvas, drawing, view);
    }
}

fn mark(canvas: &mut PixmapMut<'_>, drawing: &Drawing, view: View) {
    let Figure::Lines(lines) = &drawing.figure else {
        return;
    };
    let ink = drawing.style.color.unwrap_or(USUAL_COLOR);
    let ink = ink.faded(drawing.style.opacity);
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(ink.r, ink.g, ink.b, ink.a));
    let points = drawing.style.thickness.unwrap_or(USUAL_LINE);
    let pixels_per_point = drawing.scale / view.ratio.max(f32::EPSILON);
    let stroke = Stroke {
        width: (points * pixels_per_point).max(THINNEST),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let reach = (points * HEAD.0 + HEAD.1) * pixels_per_point;
    for line in lines {
        let spots: Vec<Spot> = line.points.iter().map(|spot| view.place(*spot)).collect();
        if let Some(path) = path(&spots, line.closed) {
            canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
        for head in heads(line, &spots, reach) {
            if let Some(path) = path(&head, true) {
                canvas.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

fn path(spots: &[Spot], closed: bool) -> Option<Path> {
    let mut builder = PathBuilder::new();
    let ([x, y], rest) = spots.split_first()?;
    builder.move_to(*x, *y);
    for [x, y] in rest {
        builder.line_to(*x, *y);
    }
    if closed {
        builder.close();
    }
    builder.finish()
}

/// The arrow heads of a line, each as a triangle.
fn heads(line: &Line, spots: &[Spot], reach: f32) -> Vec<[Spot; 3]> {
    let end = line
        .arrow_end
        .then(|| head(spots.iter().rev(), reach))
        .flatten();
    let start = line
        .arrow_start
        .then(|| head(spots.iter(), reach))
        .flatten();
    end.into_iter().chain(start).collect()
}

/// A head at the first of `spots`, pointing away from where the line is `reach` further on.
fn head<'a>(mut spots: impl Iterator<Item = &'a Spot>, reach: f32) -> Option<[Spot; 3]> {
    let tip = *spots.next()?;
    let away = |spot: &Spot| (spot[0] - tip[0]).hypot(spot[1] - tip[1]);
    let mut from = None;
    for spot in spots {
        from = Some(*spot);
        if away(spot) >= reach {
            break;
        }
    }
    let from = from.filter(|spot| away(spot) > 0.0)?;
    let length = away(&from);
    let (across, down) = ((from[0] - tip[0]) / length, (from[1] - tip[1]) / length);
    let base = [tip[0] + across * reach, tip[1] + down * reach];
    let half = reach * HEAD_SPREAD;
    Some([
        tip,
        [base[0] - down * half, base[1] + across * half],
        [base[0] + down * half, base[1] - across * half],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: image::Rgba<u8> = image::Rgba([255; 4]);

    fn line(from: Spot, to: Spot) -> Drawing {
        let mut drawing = Drawing::new(
            "line",
            Figure::Lines(vec![Line {
                points: vec![from, to],
                arrow_end: true,
                ..Line::default()
            }]),
        );
        drawing.style.color = Some(Rgba::new(200, 0, 0, 255));
        drawing.style.thickness = Some(8.0);
        drawing
    }

    #[test]
    fn a_mark_lands_on_the_same_place_in_a_smaller_picture_of_a_second_display() {
        let mut picture = RgbaImage::from_pixel(200, 100, WHITE);
        let view = View {
            corner: [1920.0, 0.0],
            ratio: 2.0,
        };
        paint(
            &mut picture,
            [&line([1960.0, 100.0], [2260.0, 100.0])],
            view,
        );
        assert_eq!(picture.get_pixel(60, 50).0, [200, 0, 0, 255]);
        assert_eq!(*picture.get_pixel(60, 60), WHITE);
        assert_eq!(*picture.get_pixel(5, 50), WHITE);
    }

    #[test]
    fn an_arrow_has_its_head_at_the_end() {
        let mut picture = RgbaImage::from_pixel(200, 100, WHITE);
        let view = View {
            corner: [0.0, 0.0],
            ratio: 1.0,
        };
        paint(&mut picture, [&line([20.0, 50.0], [180.0, 50.0])], view);
        // Wider than the line near its end, and not at its start.
        assert_ne!(*picture.get_pixel(160, 57), WHITE);
        assert_eq!(*picture.get_pixel(40, 57), WHITE);
    }

    #[test]
    fn a_marker_lets_what_is_under_it_through() {
        let mut picture = RgbaImage::from_pixel(100, 100, WHITE);
        let mut marker = line([10.0, 50.0], [90.0, 50.0]);
        marker.style.color = Some(Rgba::new(255, 220, 0, 100));
        let view = View {
            corner: [0.0, 0.0],
            ratio: 1.0,
        };
        paint(&mut picture, [&marker], view);
        let [red, green, blue, _] = picture.get_pixel(40, 50).0;
        assert!(red == 255 && green > 230 && (100..200).contains(&blue));
    }

    #[test]
    fn a_line_without_length_paints_no_head() {
        assert_eq!(head([[5.0, 5.0], [5.0, 5.0]].iter(), 10.0), None);
        assert_eq!(head([[5.0, 5.0]].iter(), 10.0), None);
    }
}
