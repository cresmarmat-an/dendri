use anyhow::{anyhow, Result};
use dendri_core::Theme;
use dendri_mascot::{
    bounds, draw_icon, theme::palette, Color, GradientStop, Mood, Paint, Pose, Shape,
};
use tiny_skia::{
    FillRule, LineCap, LineJoin, LinearGradient, PathBuilder, Pixmap, Point, RadialGradient,
    Shader, SpreadMode, Stroke, Transform,
};

/// Seconds into Dendri's idle loop that the icon shows: mid-wave, eyes open.
const ICON_MOMENT: f32 = 0.7;

/// The least opacity, of 255, at which a pixel counts as part of Dendri. The antenna's glow fades out below it.
const SEEN: u8 = 24;
/// Pixels across the picture Dendri's visible size is measured on.
const MEASURED_ON: u32 = 2048;

/// Dendri as the icon, and where its visible part is.
pub struct Artwork {
    shapes: Vec<Shape>,
    min: dendri_mascot::Point,
    max: dendri_mascot::Point,
}

impl Artwork {
    pub fn new(theme: &Theme) -> Result<Self> {
        let pose = Pose {
            time: ICON_MOMENT,
            ..Pose::still(Mood::Idle)
        };
        let shapes = draw_icon(&pose, &palette(&theme.mascot));
        let (min, max) = visible(&shapes)?;
        Ok(Self { shapes, min, max })
    }

    /** Draws Dendri in the middle of an image, scaled evenly so that what can be
    seen of it fills `fill` of the image's shorter side. */
    pub fn render(&self, fill: f32, width: u32, height: u32) -> Result<Pixmap> {
        let (min, max) = (self.min, self.max);
        let (w, h) = (width as f32, height as f32);
        let art_side = (max.x - min.x).max(max.y - min.y).max(1.0);
        let scale = w.min(h) * fill / art_side;
        let offset_x = w / 2.0 - (min.x + max.x) / 2.0 * scale;
        let offset_y = h / 2.0 - (min.y + max.y) / 2.0 * scale;
        let transform = Transform::from_row(scale, 0.0, 0.0, scale, offset_x, offset_y);
        paint(&self.shapes, width, height, transform)
    }
}

/// The box around everything that can be seen of `shapes`, in their own units.
fn visible(shapes: &[Shape]) -> Result<(dendri_mascot::Point, dendri_mascot::Point)> {
    let (min, max) = bounds(shapes);
    let scale = MEASURED_ON as f32 / (max.x - min.x).max(max.y - min.y).max(1.0);
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, -min.x * scale, -min.y * scale);
    let picture = paint(shapes, MEASURED_ON, MEASURED_ON, transform)?;
    let (left, top, right, bottom) =
        seen(&picture).ok_or_else(|| anyhow!("nothing of the mascot can be seen"))?;
    Ok((
        dendri_mascot::Point::new(min.x + left as f32 / scale, min.y + top as f32 / scale),
        dendri_mascot::Point::new(min.x + right as f32 / scale, min.y + bottom as f32 / scale),
    ))
}

/// Left, top, right and bottom of what can be seen, the last two just past it.
pub fn seen(picture: &Pixmap) -> Option<(u32, u32, u32, u32)> {
    let width = picture.width();
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for (index, pixel) in (0u32..).zip(picture.pixels()) {
        if pixel.alpha() < SEEN {
            continue;
        }
        let (x, y) = (index % width, index / width);
        let (left, top, right, bottom) = found.unwrap_or((x, y, x + 1, y + 1));
        found = Some((left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)));
    }
    found
}

fn paint(shapes: &[Shape], width: u32, height: u32, transform: Transform) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)
        .ok_or_else(|| anyhow!("cannot make a {width}x{height} image"))?;
    for shape in shapes {
        draw_shape(&mut pixmap, shape, transform);
    }
    Ok(pixmap)
}

fn skia_color(color: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(color.r, color.g, color.b, color.a)
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
}

fn stops(stops: &[GradientStop]) -> Vec<tiny_skia::GradientStop> {
    stops
        .iter()
        .map(|stop| tiny_skia::GradientStop::new(stop.offset, skia_color(stop.color)))
        .collect()
}

fn shader(paint: &Paint) -> Option<Shader<'static>> {
    match paint {
        Paint::Solid(color) => Some(Shader::SolidColor(skia_color(*color))),
        Paint::Radial {
            center,
            radius,
            stops: list,
        } => {
            let center = Point::from_xy(center.x, center.y);
            RadialGradient::new(
                center,
                0.0,
                center,
                *radius,
                stops(list),
                SpreadMode::Pad,
                Transform::identity(),
            )
        }
        Paint::Linear {
            from,
            to,
            stops: list,
        } => LinearGradient::new(
            Point::from_xy(from.x, from.y),
            Point::from_xy(to.x, to.y),
            stops(list),
            SpreadMode::Pad,
            Transform::identity(),
        ),
    }
}

fn polyline(points: &[dendri_mascot::Point], closed: bool) -> Option<tiny_skia::Path> {
    let (first, rest) = points.split_first()?;
    let mut builder = PathBuilder::new();
    builder.move_to(first.x, first.y);
    rest.iter()
        .for_each(|point| builder.line_to(point.x, point.y));
    if closed {
        builder.close();
    }
    builder.finish()
}

fn draw_shape(pixmap: &mut Pixmap, shape: &Shape, transform: Transform) {
    match shape {
        Shape::Fill { outline, paint } => {
            let (Some(path), Some(shader)) = (polyline(outline, true), shader(paint)) else {
                return;
            };
            let paint = tiny_skia::Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
        Shape::Stroke {
            points,
            width,
            color,
            closed,
        } => {
            let Some(path) = polyline(points, *closed) else {
                return;
            };
            let paint = tiny_skia::Paint {
                shader: Shader::SolidColor(skia_color(*color)),
                anti_alias: true,
                ..Default::default()
            };
            let stroke = Stroke {
                width: *width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs;
    use dendri_core::Shade;

    fn artwork() -> Artwork {
        Artwork::new(&Theme::built_in(Shade::Light)).expect("the mascot can be drawn")
    }

    /// Dendri touches the top and the bottom and stands in the middle, at every size.
    #[test]
    fn square_icons_are_filled_from_top_to_bottom() {
        let artwork = artwork();
        for size in outputs::ICO_SIZES.into_iter().chain([44, 512]) {
            let picture = artwork
                .render(outputs::ICON_FILL, size, size)
                .expect("the icon can be drawn");
            let (left, top, right, bottom) = seen(&picture).expect("something is drawn");
            assert_eq!((top, bottom), (0, size), "{size} px");
            assert!(
                left.abs_diff(size - right) <= 1,
                "{size} px: {left} and {right}"
            );
        }
    }

    /// Wide images keep Dendri's shape, never stretched.
    #[test]
    fn dendri_keeps_its_proportions_in_every_shape_of_image() {
        let artwork = artwork();
        let shape = |width, height| {
            let picture = artwork.render(0.7, width, height).expect("drawn");
            let (left, top, right, bottom) = seen(&picture).expect("something is drawn");
            (right - left) as f32 / (bottom - top) as f32
        };
        assert!((shape(512, 512) - shape(1240, 600)).abs() < 0.01);
    }
}
