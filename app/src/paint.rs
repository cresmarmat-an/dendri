/*!
    Drawing helpers that give the UI its depth: gradient fills, soft glows,
    raised surfaces with a lit top edge, and the vector mascot. Everything is
    built from triangle meshes so the GPU draws it in one pass, with a thin
    transparent rim on every edge for smooth anti-aliasing.
*/

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use dendri_core::Shade;
use dendri_mascot::{centroid, Paint, Point, Shape as MascotShape, DESIGN_SIZE};
use egui::epaint::{Mesh, Shadow, Shape};
use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

use crate::look::{color, radius, Look};

/// Straight pieces in a small rounded corner; a larger one gets more, so it stays smooth.
const CORNER_SEGMENTS: usize = 8;
const SEGMENTS_PER_ROOT_POINT: f32 = 2.0;
const CIRCLE_SEGMENTS: usize = 48;
const GRADIENT_RINGS: usize = 3;
const GLOW_RINGS: usize = 5;

/// Outline of a rounded rectangle, clockwise from the top-left arc.
pub fn rounded_rect_points(rect: Rect, corner: f32) -> Vec<Pos2> {
    let corner = corner
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let centers = [
        (Pos2::new(rect.left() + corner, rect.top() + corner), PI),
        (
            Pos2::new(rect.right() - corner, rect.top() + corner),
            PI + FRAC_PI_2,
        ),
        (
            Pos2::new(rect.right() - corner, rect.bottom() - corner),
            0.0,
        ),
        (
            Pos2::new(rect.left() + corner, rect.bottom() - corner),
            FRAC_PI_2,
        ),
    ];
    let segments = ((corner.sqrt() * SEGMENTS_PER_ROOT_POINT) as usize).max(CORNER_SEGMENTS);
    let mut points = Vec::with_capacity(4 * (segments + 1));
    for (center, start) in centers {
        for step in 0..=segments {
            let angle = start + FRAC_PI_2 * step as f32 / segments as f32;
            points.push(center + Vec2::angled(angle) * corner);
        }
    }
    points
}

/// Outline of a circle.
pub fn circle_points(center: Pos2, radius: f32) -> Vec<Pos2> {
    (0..CIRCLE_SEGMENTS)
        .map(|step| center + Vec2::angled(TAU * step as f32 / CIRCLE_SEGMENTS as f32) * radius)
        .collect()
}

/** Fills a polygon that is star-shaped around `center`. `rings` adds inner
rings so non-linear paints such as radial gradients shade smoothly, and
`feather` adds a rim that fades to transparent for anti-aliasing. */
pub fn fill_polygon(
    mesh: &mut Mesh,
    center: Pos2,
    outline: &[Pos2],
    rings: usize,
    feather: f32,
    color_at: impl Fn(Pos2) -> Color32,
) {
    let count = outline.len();
    if count < 3 {
        return;
    }
    let rings = rings.max(1);
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, color_at(center));
    for ring in 1..=rings {
        let t = ring as f32 / rings as f32;
        for point in outline {
            let position = center + (*point - center) * t;
            mesh.colored_vertex(position, color_at(position));
        }
    }
    let ring_start = |ring: usize| base + 1 + ((ring - 1) * count) as u32;
    for index in 0..count {
        let next = (index + 1) % count;
        let first = ring_start(1);
        mesh.add_triangle(base, first + index as u32, first + next as u32);
    }
    for ring in 1..rings {
        let inner = ring_start(ring);
        let outer = ring_start(ring + 1);
        for index in 0..count {
            let next = (index + 1) % count;
            add_quad(
                mesh,
                inner + index as u32,
                inner + next as u32,
                outer + next as u32,
                outer + index as u32,
            );
        }
    }
    if feather <= 0.0 {
        return;
    }
    let edge = ring_start(rings);
    let rim = mesh.vertices.len() as u32;
    for (index, normal) in outward_normals(outline).into_iter().enumerate() {
        // Premultiplied transparent, so the rim fades without a dark fringe.
        mesh.colored_vertex(outline[index] + normal * feather, Color32::TRANSPARENT);
    }
    for index in 0..count {
        let next = (index + 1) % count;
        add_quad(
            mesh,
            edge + index as u32,
            edge + next as u32,
            rim + next as u32,
            rim + index as u32,
        );
    }
}

fn add_quad(mesh: &mut Mesh, a: u32, b: u32, c: u32, d: u32) {
    mesh.add_triangle(a, b, c);
    mesh.add_triangle(a, c, d);
}

/// Per-vertex normals pointing away from the polygon, whichever way it winds.
fn outward_normals(outline: &[Pos2]) -> Vec<Vec2> {
    let count = outline.len();
    let doubled_area: f32 = (0..count)
        .map(|index| {
            let (a, b) = (outline[index], outline[(index + 1) % count]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let sign = if doubled_area >= 0.0 { 1.0 } else { -1.0 };
    let edge_normal = |index: usize| {
        let edge = outline[(index + 1) % count] - outline[index];
        Vec2::new(edge.y, -edge.x).normalized() * sign
    };
    (0..count)
        .map(|index| {
            let previous = edge_normal((index + count - 1) % count);
            let current = edge_normal(index);
            let sum = previous + current;
            if sum.length_sq() < 1e-6 {
                current
            } else {
                sum.normalized()
            }
        })
        .collect()
}

/// One physical pixel, the width of the anti-aliasing rim.
pub fn pixel(painter: &Painter) -> f32 {
    1.0 / painter.pixels_per_point()
}

/// A rounded rectangle shaded from `top` to `bottom`.
pub fn vertical_gradient(
    painter: &Painter,
    rect: Rect,
    corner: f32,
    top: Color32,
    bottom: Color32,
) {
    painter.add(gradient_shape(rect, corner, top, bottom, pixel(painter)));
}

/// The shape behind `vertical_gradient`.
pub fn gradient_shape(
    rect: Rect,
    corner: f32,
    top: Color32,
    bottom: Color32,
    feather: f32,
) -> Shape {
    let mut mesh = Mesh::default();
    let outline = rounded_rect_points(rect, corner);
    fill_polygon(&mut mesh, rect.center(), &outline, 1, feather, |position| {
        let t = ((position.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        top.lerp_to_gamma(bottom, t)
    });
    Shape::mesh(mesh)
}

/// A soft round light that fades to nothing at `radius`.
pub fn glow(painter: &Painter, center: Pos2, radius: f32, tint: Color32) {
    if radius <= 0.0 || tint.a() == 0 {
        return;
    }
    let mut mesh = Mesh::default();
    let outline = circle_points(center, radius);
    fill_polygon(&mut mesh, center, &outline, GLOW_RINGS, 0.0, |position| {
        let t = (position.distance(center) / radius).clamp(0.0, 1.0);
        let falloff = (1.0 - t) * (1.0 - t);
        tint.gamma_multiply(falloff)
    });
    painter.add(Shape::mesh(mesh));
}

/// The window backdrop: the sky gradient with two drifting color lights for depth.
pub fn sky(painter: &Painter, rect: Rect, look: &Look, time: f32) {
    let palette = &look.theme.palette;
    vertical_gradient(
        painter,
        rect,
        look.theme.radius.window,
        color(palette.sky_top),
        color(palette.sky_bottom),
    );
    let clipped = painter.with_clip_rect(rect.shrink(look.theme.radius.window * 0.3));
    let drift = Vec2::new((time * 0.11).sin(), (time * 0.07).cos()) * rect.width() * 0.03;
    let size = rect.width().max(rect.height());
    glow(
        &clipped,
        rect.left_top() + rect.size() * Vec2::new(0.18, 0.2) + drift,
        size * 0.45,
        color(palette.glow).gamma_multiply(0.55),
    );
    glow(
        &clipped,
        rect.left_top() + rect.size() * Vec2::new(0.86, 0.92) - drift,
        size * 0.5,
        color(look.theme.mascot.spark).gamma_multiply(0.22),
    );
}

/// How a raised surface should look this frame.
pub struct Raised {
    pub rect: Rect,
    pub corner: f32,
    pub top: Color32,
    pub bottom: Color32,
    /// Points the surface floats above the page; shadows grow with it.
    pub lift: f32,
}

/** Draws a surface that sits above the page: a soft shadow under it, a gradient
body, a lit top edge and a hairline outline. */
pub fn raised(painter: &Painter, look: &Look, surface: &Raised) {
    let tokens = &look.theme.shadow;
    let rect = surface.rect.translate(Vec2::new(0.0, -surface.lift));
    let shadow = raised_shadow(look, surface.lift);
    painter.add(shadow.as_shape(rect, radius(surface.corner)));
    vertical_gradient(painter, rect, surface.corner, surface.top, surface.bottom);
    let highlight = color(tokens.inner_highlight);
    let lit_edge = rect.shrink(1.0);
    painter.add(Shape::line(
        top_arc(lit_edge, surface.corner - 1.0),
        Stroke::new(1.0, highlight),
    ));
    painter.rect_stroke(
        rect,
        radius(surface.corner),
        Stroke::new(1.0, color(look.theme.palette.outline)),
        egui::StrokeKind::Inside,
    );
}

/// The highest a raised control floats, in shadow steps.
const MAX_ELEVATION: f32 = 6.0;

/// The shadow under a raised control; it deepens and softens as the control lifts.
pub fn raised_shadow(look: &Look, lift: f32) -> Shadow {
    let elevation = (lift.max(0.0) + 1.0).min(MAX_ELEVATION);
    Shadow {
        offset: [0, to_i8(2.0 + elevation * 1.5)],
        blur: to_u8(6.0 + elevation * 4.0),
        spread: 0,
        color: color(look.theme.palette.shadow).gamma_multiply(0.55 + elevation * 0.06),
    }
}

/// The soft shadow under a card, from the theme's shadow tokens.
pub fn card_shadow(look: &Look) -> Shadow {
    let tokens = &look.theme.shadow;
    Shadow {
        offset: [0, to_i8(tokens.offset_y)],
        blur: to_u8(tokens.blur),
        spread: to_u8(tokens.spread),
        color: color(look.theme.palette.shadow),
    }
}

/** Room a shadow needs around its surface on every side, so a window edge or a
scroll area never cuts it off. Rounded up to whole points. */
pub fn shadow_room(shadow: &Shadow) -> f32 {
    let margin = shadow.margin();
    margin
        .left
        .max(margin.right)
        .max(margin.top)
        .max(margin.bottom)
        .max(0.0)
        .ceil()
}

/** Room around content holding raised controls at their highest lift, per side
and rounded up. The sides match so content stays centered. */
pub fn controls_room(look: &Look) -> egui::Margin {
    let margin = raised_shadow(look, MAX_ELEVATION).margin();
    let whole = |value: f32| value.max(0.0).ceil().min(f32::from(i8::MAX)) as i8;
    let side = whole(margin.left.max(margin.right));
    egui::Margin {
        left: side,
        right: side,
        top: whole(margin.top),
        bottom: whole(margin.bottom),
    }
}

/// The upper half of a rounded rectangle's outline, for the lit edge.
fn top_arc(rect: Rect, corner: f32) -> Vec<Pos2> {
    let corner = corner.max(0.0);
    let mut points = Vec::with_capacity(2 * CORNER_SEGMENTS + 2);
    let left = Pos2::new(rect.left() + corner, rect.top() + corner);
    let right = Pos2::new(rect.right() - corner, rect.top() + corner);
    for step in 0..=CORNER_SEGMENTS {
        let angle = PI + FRAC_PI_2 * 0.5 + FRAC_PI_2 * 0.5 * step as f32 / CORNER_SEGMENTS as f32;
        points.push(left + Vec2::angled(angle) * corner);
    }
    for step in 0..=CORNER_SEGMENTS {
        let angle = PI + FRAC_PI_2 + FRAC_PI_2 * 0.5 * step as f32 / CORNER_SEGMENTS as f32;
        points.push(right + Vec2::angled(angle) * corner);
    }
    points
}

/// A card's fill at its top and bottom edge. Both are opaque so nothing shows through.
pub fn card_colors(look: &Look) -> (Color32, Color32) {
    let palette = &look.theme.palette;
    (
        opaque(color(palette.surface_raised), look.shade),
        opaque(color(palette.surface), look.shade),
    )
}

/// Drops any transparency, so a theme override cannot turn cards back into glass.
fn opaque(value: Color32, shade: Shade) -> Color32 {
    let [r, g, b, a] = value.to_srgba_unmultiplied();
    if a == u8::MAX {
        return value;
    }
    // Blend onto the page such a card would lie on: white in the light look, black in the dark.
    let page = match shade {
        Shade::Light => 255.0,
        Shade::Dark => 0.0,
    };
    let mix = |channel: u8| {
        let alpha = f32::from(a) / 255.0;
        (f32::from(channel) * alpha + page * (1.0 - alpha)).round() as u8
    };
    Color32::from_rgb(mix(r), mix(g), mix(b))
}

/// The card's shapes, for callers that paint the card after laying out its content.
pub fn card_shapes(look: &Look, rect: Rect, feather: f32) -> Vec<Shape> {
    let palette = &look.theme.palette;
    let shadow_tokens = &look.theme.shadow;
    let shadow = card_shadow(look);
    let corner = look.theme.radius.card;
    let (top, bottom) = card_colors(look);
    vec![
        shadow.as_shape(rect, radius(corner)).into(),
        gradient_shape(rect, corner, top, bottom, feather),
        Shape::line(
            top_arc(rect.shrink(1.0), corner - 1.0),
            Stroke::new(1.0, color(shadow_tokens.inner_highlight)),
        ),
        Shape::rect_stroke(
            rect,
            radius(corner),
            Stroke::new(1.0, color(palette.outline)),
            egui::StrokeKind::Inside,
        ),
    ]
}

fn to_i8(value: f32) -> i8 {
    value.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8
}

fn to_u8(value: f32) -> u8 {
    value.round().clamp(0.0, f32::from(u8::MAX)) as u8
}

/// Converts the mascot's straight-alpha float color.
fn mascot_color(value: dendri_mascot::Color) -> Color32 {
    let channel = |unit: f32| (unit.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(
        channel(value.r),
        channel(value.g),
        channel(value.b),
        channel(value.a),
    )
}

/// Draws mascot shapes, designed in a `DESIGN_SIZE` square, into `rect`.
pub fn mascot(painter: &Painter, rect: Rect, shapes: &[MascotShape]) {
    vector(painter, shapes, &mascot_placement(rect));
}

/// Where a point of the mascot's design lands when it is drawn into `rect`.
pub fn mascot_point(rect: Rect, point: Point) -> Pos2 {
    mascot_placement(rect).to_screen(point)
}

fn mascot_placement(rect: Rect) -> Placement {
    let scale = rect.width().min(rect.height()) / DESIGN_SIZE;
    Placement {
        origin: rect.center() - Vec2::splat(DESIGN_SIZE * scale / 2.0),
        scale,
        turn: 0.0,
        opacity: 1.0,
    }
}

/// Where vector art in design units lands on screen.
pub struct Placement {
    /// Where the design's origin lands.
    pub origin: Pos2,
    /// Points per design unit.
    pub scale: f32,
    /// Clockwise turn around the origin, in radians.
    pub turn: f32,
    /// Multiplies every color's opacity, for fading the art in and out.
    pub opacity: f32,
}

impl Placement {
    fn to_screen(&self, point: Point) -> Pos2 {
        let (sin, cos) = self.turn.sin_cos();
        let turned = Vec2::new(point.x * cos - point.y * sin, point.x * sin + point.y * cos);
        self.origin + turned * self.scale
    }

    fn to_design(&self, position: Pos2) -> Point {
        let local = (position - self.origin) / self.scale.max(f32::EPSILON);
        let (sin, cos) = (-self.turn).sin_cos();
        Point::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos)
    }

    fn color(&self, value: dendri_mascot::Color) -> Color32 {
        mascot_color(value).gamma_multiply(self.opacity.clamp(0.0, 1.0))
    }
}

/// Draws vector art from the mascot crate, such as Dendri as its pointer, at `placement`.
pub fn vector(painter: &Painter, shapes: &[MascotShape], placement: &Placement) {
    let feather = pixel(painter);
    for shape in shapes {
        match shape {
            MascotShape::Fill { outline, paint } => {
                let screen: Vec<Pos2> = outline
                    .iter()
                    .map(|point| placement.to_screen(*point))
                    .collect();
                let center = placement.to_screen(centroid(outline));
                let rings = if matches!(paint, Paint::Solid(_)) {
                    1
                } else {
                    GRADIENT_RINGS
                };
                let mut mesh = Mesh::default();
                fill_polygon(&mut mesh, center, &screen, rings, feather, |position| {
                    placement.color(paint.color_at(placement.to_design(position)))
                });
                painter.add(Shape::mesh(mesh));
            }
            MascotShape::Stroke {
                points,
                width,
                color,
                closed,
            } => {
                let screen: Vec<Pos2> = points
                    .iter()
                    .map(|point| placement.to_screen(*point))
                    .collect();
                let stroke = Stroke::new(width * placement.scale, placement.color(*color));
                if *closed {
                    painter.add(Shape::closed_line(screen, stroke));
                    continue;
                }
                let ends = (screen.first().copied(), screen.last().copied());
                painter.add(Shape::line(screen, stroke));
                // Round caps, which egui's line tessellator does not draw.
                if let (Some(start), Some(end)) = ends {
                    painter.circle_filled(start, stroke.width / 2.0, stroke.color);
                    painter.circle_filled(end, stroke.width / 2.0, stroke.color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_has_four_arcs() {
        let points = rounded_rect_points(
            Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 40.0)),
            10.0,
        );
        assert_eq!(points.len(), 4 * (CORNER_SEGMENTS + 1));
        let large = rounded_rect_points(Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.0)), 200.0);
        assert!(large.len() > 2 * points.len());
        assert!(points.iter().all(|point| point.x >= -0.01
            && point.x <= 100.01
            && point.y >= -0.01
            && point.y <= 40.01));
    }

    #[test]
    fn normals_point_outward_for_either_winding() {
        let square = vec![
            Pos2::new(0.0, 0.0),
            Pos2::new(10.0, 0.0),
            Pos2::new(10.0, 10.0),
            Pos2::new(0.0, 10.0),
        ];
        let center = Pos2::new(5.0, 5.0);
        for outline in [square.clone(), square.into_iter().rev().collect()] {
            for (point, normal) in outline.iter().zip(outward_normals(&outline)) {
                assert!((*point - center).dot(normal) > 0.0);
            }
        }
    }

    #[test]
    fn fill_builds_expected_mesh() {
        let outline = circle_points(Pos2::new(50.0, 50.0), 20.0);
        let mut mesh = Mesh::default();
        fill_polygon(&mut mesh, Pos2::new(50.0, 50.0), &outline, 2, 1.0, |_| {
            Color32::WHITE
        });
        let count = outline.len();
        assert_eq!(mesh.vertices.len(), 1 + 2 * count + count);
        assert_eq!(mesh.indices.len(), 3 * (count + 2 * count + 2 * count));
        assert!(mesh.is_valid());
    }

    #[test]
    fn a_placement_maps_design_units_both_ways() {
        let placement = Placement {
            origin: Pos2::new(40.0, 60.0),
            scale: 0.5,
            turn: 0.3,
            opacity: 1.0,
        };
        let point = Point::new(12.0, -30.0);
        let back = placement.to_design(placement.to_screen(point));
        assert!((back.x - point.x).abs() < 1e-3 && (back.y - point.y).abs() < 1e-3);
        assert_eq!(
            placement.to_screen(Point::new(0.0, 0.0)),
            Pos2::new(40.0, 60.0)
        );
    }
}
