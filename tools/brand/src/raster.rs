use anyhow::{anyhow, Result};
use axon_core::{Rgba, Theme};
use axon_mascot::{bounds, draw, theme::palette, Color, GradientStop, Mood, Paint, Pose, Shape};
use tiny_skia::{
    FillRule, LineCap, LineJoin, LinearGradient, PathBuilder, Pixmap, Point, RadialGradient, Rect,
    Shader, SpreadMode, Stroke, Transform,
};

use crate::outputs::Art;

/// Share of a tile's side taken by its corner radius.
const TILE_CORNER: f32 = 0.24;
/// Share of a tile's side the mascot fills.
const TILE_MASCOT: f32 = 0.84;

pub fn render(art: &Art, width: u32, height: u32, theme: &Theme) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)
        .ok_or_else(|| anyhow!("cannot make a {width}x{height} image"))?;
    let (w, h) = (width as f32, height as f32);
    let side = w.min(h);
    let fill = match art {
        Art::Tile => {
            tile_background(&mut pixmap, w, h, theme)?;
            TILE_MASCOT
        }
        Art::Mark { fill } => *fill,
    };
    let shapes = draw(&Pose::still(Mood::Idle), &palette(&theme.mascot));
    /* Fit the drawn art, not the whole design square, so Ion stays as large as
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

fn theme_color(rgba: Rgba) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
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

fn polyline(points: &[axon_mascot::Point], closed: bool) -> Option<tiny_skia::Path> {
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

fn tile_background(pixmap: &mut Pixmap, width: f32, height: f32, theme: &Theme) -> Result<()> {
    let radius = width.min(height) * TILE_CORNER;
    let rect = Rect::from_xywh(0.0, 0.0, width, height).ok_or_else(|| anyhow!("empty tile"))?;
    let path =
        rounded_rect(rect, radius).ok_or_else(|| anyhow!("cannot build the tile outline"))?;
    let palette = &theme.palette;
    let gradient = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(width * 0.4, height),
        vec![
            tiny_skia::GradientStop::new(0.0, theme_color(palette.sky_top)),
            tiny_skia::GradientStop::new(1.0, theme_color(palette.sky_bottom)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .ok_or_else(|| anyhow!("cannot build the tile gradient"))?;
    let paint = tiny_skia::Paint {
        shader: gradient,
        anti_alias: true,
        ..Default::default()
    };
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    let rim = tiny_skia::Paint {
        shader: Shader::SolidColor(theme_color(theme.shadow.inner_highlight)),
        anti_alias: true,
        ..Default::default()
    };
    let stroke = Stroke {
        width: (width / 128.0).max(1.0),
        ..Default::default()
    };
    pixmap.stroke_path(&path, &rim, &stroke, Transform::identity(), None);
    Ok(())
}

/// Rounded rectangle from four quarter arcs (cubic approximation).
fn rounded_rect(rect: Rect, radius: f32) -> Option<tiny_skia::Path> {
    const KAPPA: f32 = 0.552_284_8;
    let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let k = r * KAPPA;
    let mut builder = PathBuilder::new();
    builder.move_to(left + r, top);
    builder.line_to(right - r, top);
    builder.cubic_to(right - r + k, top, right, top + r - k, right, top + r);
    builder.line_to(right, bottom - r);
    builder.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    builder.line_to(left + r, bottom);
    builder.cubic_to(left + r - k, bottom, left, bottom - r + k, left, bottom - r);
    builder.line_to(left, top + r);
    builder.cubic_to(left, top + r - k, left + r - k, top, left + r, top);
    builder.close();
    builder.finish()
}
