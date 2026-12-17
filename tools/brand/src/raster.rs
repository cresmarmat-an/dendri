use anyhow::{anyhow, Result};
use dendri_core::Theme;
use dendri_mascot::{bounds, draw, theme::palette, Color, GradientStop, Mood, Paint, Pose, Shape};
use tiny_skia::{
    FillRule, LineCap, LineJoin, LinearGradient, PathBuilder, Pixmap, Point, RadialGradient,
    Shader, SpreadMode, Stroke, Transform,
};

/// Seconds into Dendri's idle loop that the icon shows: mid-wave, eyes open.
const ICON_MOMENT: f32 = 0.7;

pub fn render(fill: f32, width: u32, height: u32, theme: &Theme) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)
        .ok_or_else(|| anyhow!("cannot make a {width}x{height} image"))?;
    let (w, h) = (width as f32, height as f32);
    let side = w.min(h);
    let pose = Pose {
        time: ICON_MOMENT,
        ..Pose::still(Mood::Idle)
    };
    let shapes = draw(&pose, &palette(&theme.mascot));
    /* Fit the drawn art, not the whole design square, so Dendri stays as large as
    possible at the 16 and 24 pixel icon sizes. */
    let (min, max) = bounds(&shapes);
    let art_side = (max.x - min.x).max(max.y - min.y).max(1.0);
    let scale = side * fill / art_side;
    let offset_x = w / 2.0 - (min.x + max.x) / 2.0 * scale;
    let offset_y = h / 2.0 - (min.y + max.y) / 2.0 * scale;
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, offset_x, offset_y);
    for shape in &shapes {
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
