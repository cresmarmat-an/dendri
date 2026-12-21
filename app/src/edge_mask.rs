/*!
    Fades a scroll area's content out at its edges by lowering the alpha of the
    shapes themselves, so what slides under a header melts into whatever is
    really behind it (the drifting sky, a mascot, the desktop) instead of
    meeting a painted strip that can only guess that color.

    Shapes crossing a fade band are turned into triangle meshes, cut along
    horizontal lines inside the band so the fade follows a smooth curve rather
    than stretching across a whole card, and every vertex takes the band's
    alpha at its height. Text keeps its glyph cache and fades as one piece.
*/

use std::sync::Arc;

use egui::epaint::{Mesh, Tessellator, Vertex};
use egui::layers::ShapeIdx;
use egui::{Color32, Context, LayerId, Pos2, Rect, Shape};

/// Cuts per fade band; more cuts follow the ease curve more closely.
const CUTS_PER_BAND: usize = 6;

/// How a scroll view fades at its top and bottom edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeMask {
    /// The visible area of the scroll view, in points.
    pub view: Rect,
    /// How tall each fade band is, in points.
    pub fade: f32,
    /// How strongly the top edge fades: 0 shows content fully, 1 fades to clear.
    pub top: f32,
    /// How strongly the bottom edge fades, as for `top`.
    pub bottom: f32,
}

impl EdgeMask {
    pub fn is_active(&self) -> bool {
        self.fade > 0.0 && (self.top > 0.0 || self.bottom > 0.0)
    }

    /// The opacity content keeps at a screen height.
    pub fn alpha(&self, y: f32) -> f32 {
        let fade = self.fade.max(f32::EPSILON);
        let from_top = ease(((y - self.view.top()) / fade).clamp(0.0, 1.0));
        let from_bottom = ease(((self.view.bottom() - y) / fade).clamp(0.0, 1.0));
        let top = 1.0 - self.top.clamp(0.0, 1.0) * (1.0 - from_top);
        let bottom = 1.0 - self.bottom.clamp(0.0, 1.0) * (1.0 - from_bottom);
        top * bottom
    }

    /// The heights where meshes are cut so the fade follows its curve.
    fn cuts(&self) -> Vec<f32> {
        let mut cuts = Vec::with_capacity(2 * (CUTS_PER_BAND + 1));
        let band = |start: f32, cuts: &mut Vec<f32>| {
            for step in 0..=CUTS_PER_BAND {
                cuts.push(start + self.fade * step as f32 / CUTS_PER_BAND as f32);
            }
        };
        if self.top > 0.0 {
            band(self.view.top(), &mut cuts);
        }
        if self.bottom > 0.0 {
            band(self.view.bottom() - self.fade, &mut cuts);
        }
        cuts
    }

    /** The opacity a piece of text keeps. Short text takes the fade at its
    middle. Text taller than a band, such as a long box of pasted text, takes
    the fade at its visible point nearest the middle of the view, so a tall
    block is never faded out whole because its middle lies off screen. */
    pub fn text_alpha(&self, bounds: Rect) -> f32 {
        if bounds.height() <= self.fade {
            return self.alpha(bounds.center().y);
        }
        let top = bounds.top().max(self.view.top());
        let bottom = bounds.bottom().min(self.view.bottom());
        if top > bottom {
            return self.alpha(bounds.center().y);
        }
        self.alpha(self.view.center().y.clamp(top, bottom))
    }

    /// Whether a shape's bounds reach into a band that fades.
    fn touches_fade(&self, bounds: Rect) -> bool {
        let top_band = self.top > 0.0 && bounds.top() < self.view.top() + self.fade;
        let bottom_band = self.bottom > 0.0 && bounds.bottom() > self.view.bottom() - self.fade;
        top_band || bottom_band
    }
}

/// Smoothstep, so the fade starts and ends without a visible crease.
fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/** Applies `mask` to the shapes painted on `layer` from `from` up to `to`.

Read `from` and `to` with `next_shape` around the content, so shapes the
scroll area adds afterwards, such as its scroll bar, stay as they are. */
pub fn apply(ctx: &Context, layer: LayerId, from: ShapeIdx, to: ShapeIdx, mask: &EdgeMask) {
    if !mask.is_active() || to.0 <= from.0 {
        return;
    }
    let pixels_per_point = ctx.pixels_per_point();
    let options = ctx.tessellation_options(|options| *options);
    /* Text is never tessellated here, so the font atlas size is not needed; an
    empty disc list only costs the tessellator a slower circle path. */
    let mut tessellator = Tessellator::new(pixels_per_point, options, [1, 1], Vec::new());
    let cuts = mask.cuts();
    ctx.graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for index in from.0..to.0 {
            list.mutate_shape(ShapeIdx(index), |clipped| {
                tessellator.set_clip_rect(clipped.clip_rect);
                let shape = std::mem::replace(&mut clipped.shape, Shape::Noop);
                clipped.shape = fade_shape(shape, mask, &cuts, &mut tessellator);
            });
        }
    });
}

/// Where the next shape painted on `layer` will go.
pub fn next_shape(ctx: &Context, layer: LayerId) -> ShapeIdx {
    ctx.graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(ShapeIdx(0), |list| list.next_idx())
    })
}

fn fade_shape(shape: Shape, mask: &EdgeMask, cuts: &[f32], tessellator: &mut Tessellator) -> Shape {
    match shape {
        Shape::Noop | Shape::Callback(_) | Shape::Clear(_) => shape,
        Shape::Vec(shapes) => Shape::Vec(
            shapes
                .into_iter()
                .map(|inner| fade_shape(inner, mask, cuts, tessellator))
                .collect(),
        ),
        Shape::Text(mut text) => {
            let bounds = text.visual_bounding_rect();
            if mask.touches_fade(bounds) {
                text.opacity_factor *= mask.text_alpha(bounds);
            }
            Shape::Text(text)
        }
        other => {
            let bounds = other.visual_bounding_rect();
            if !bounds.is_positive() || !mask.touches_fade(bounds) {
                return other;
            }
            let mut mesh = match other {
                Shape::Mesh(mesh) => Arc::unwrap_or_clone(mesh),
                plain => {
                    let mut mesh = Mesh::default();
                    tessellator.tessellate_shape(plain, &mut mesh);
                    mesh
                }
            };
            mesh = cut_mesh(&mesh, cuts);
            for vertex in &mut mesh.vertices {
                vertex.color = vertex.color.gamma_multiply(mask.alpha(vertex.pos.y));
            }
            Shape::mesh(mesh)
        }
    }
}

/// Splits every triangle of `mesh` along each horizontal line in `cuts`.
fn cut_mesh(mesh: &Mesh, cuts: &[f32]) -> Mesh {
    let mut out = Mesh::with_texture(mesh.texture_id);
    let mut pending: Vec<[Vertex; 3]> = Vec::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let corner = |slot: usize| mesh.vertices.get(triangle[slot] as usize).copied();
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        pending.clear();
        pending.push([a, b, c]);
        for &cut in cuts {
            let mut next = Vec::with_capacity(pending.len() + 2);
            for piece in &pending {
                split_triangle(*piece, cut, &mut next);
            }
            pending = next;
        }
        for piece in &pending {
            let base = out.vertices.len() as u32;
            out.vertices.extend_from_slice(piece);
            out.indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    }
    out
}

/// Splits a triangle along the line `y = cut`, or keeps it whole if the line misses it.
fn split_triangle(triangle: [Vertex; 3], cut: f32, out: &mut Vec<[Vertex; 3]>) {
    let above = triangle.map(|vertex| vertex.pos.y < cut);
    let count = above.iter().filter(|&&is_above| is_above).count();
    if count == 0 || count == 3 {
        out.push(triangle);
        return;
    }
    // The vertex alone on its side of the line, and the two on the other side.
    let lone = if count == 1 {
        above.iter().position(|&is_above| is_above)
    } else {
        above.iter().position(|&is_above| !is_above)
    };
    let Some(lone) = lone else {
        out.push(triangle);
        return;
    };
    let solo = triangle[lone];
    let first = triangle[(lone + 1) % 3];
    let second = triangle[(lone + 2) % 3];
    let near_first = cross(solo, first, cut);
    let near_second = cross(solo, second, cut);
    // Keep the original winding: solo, first, second.
    out.push([solo, near_first, near_second]);
    out.push([near_first, first, second]);
    out.push([near_first, second, near_second]);
}

/// The point where the edge from `from` to `to` crosses `y = cut`.
fn cross(from: Vertex, to: Vertex, cut: f32) -> Vertex {
    let span = to.pos.y - from.pos.y;
    let t = if span.abs() <= f32::EPSILON {
        0.0
    } else {
        ((cut - from.pos.y) / span).clamp(0.0, 1.0)
    };
    Vertex {
        pos: lerp_pos(from.pos, to.pos, t),
        uv: lerp_pos(from.uv, to.uv, t),
        color: lerp_color(from.color, to.color, t),
    }
}

fn lerp_pos(from: Pos2, to: Pos2, t: f32) -> Pos2 {
    from + (to - from) * t
}

fn lerp_color(from: Color32, to: Color32, t: f32) -> Color32 {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask() -> EdgeMask {
        EdgeMask {
            view: Rect::from_min_max(Pos2::new(0.0, 100.0), Pos2::new(200.0, 500.0)),
            fade: 40.0,
            top: 1.0,
            bottom: 1.0,
        }
    }

    fn vertex(x: f32, y: f32) -> Vertex {
        Vertex {
            pos: Pos2::new(x, y),
            uv: Pos2::ZERO,
            color: Color32::WHITE,
        }
    }

    fn area(triangle: &[Vertex; 3]) -> f32 {
        let [a, b, c] = triangle.map(|vertex| vertex.pos);
        ((b - a).x * (c - a).y - (b - a).y * (c - a).x) * 0.5
    }

    #[test]
    fn a_tall_block_of_text_stays_visible_when_its_middle_is_off_screen() {
        let mask = mask();
        // A pasted block from inside the view down far past its bottom edge.
        let tall = Rect::from_min_max(Pos2::new(0.0, 160.0), Pos2::new(200.0, 5_000.0));
        assert!(
            mask.alpha(tall.center().y) < 1e-6,
            "fading by the middle hid it"
        );
        assert!((mask.text_alpha(tall) - 1.0).abs() < 1e-6);
        let line = Rect::from_min_max(Pos2::new(0.0, 480.0), Pos2::new(200.0, 496.0));
        assert_eq!(mask.text_alpha(line), mask.alpha(line.center().y));
    }

    #[test]
    fn the_fade_is_clear_at_the_edge_and_whole_past_the_band() {
        let mask = mask();
        assert!(mask.alpha(100.0).abs() < 1e-6);
        assert!((mask.alpha(140.0) - 1.0).abs() < 1e-6);
        assert!((mask.alpha(300.0) - 1.0).abs() < 1e-6);
        assert!(mask.alpha(480.0) > 0.0 && mask.alpha(480.0) < 1.0);
        assert!(mask.alpha(500.0).abs() < 1e-6);
        assert!(mask.alpha(110.0) < mask.alpha(120.0));
    }

    #[test]
    fn an_edge_resting_at_its_end_does_not_fade() {
        let mask = EdgeMask { top: 0.0, ..mask() };
        assert!((mask.alpha(100.0) - 1.0).abs() < 1e-6);
        assert!(!EdgeMask {
            top: 0.0,
            bottom: 0.0,
            ..mask
        }
        .is_active());
    }

    #[test]
    fn a_split_triangle_covers_the_same_area_with_the_same_winding() {
        let triangle = [vertex(0.0, 0.0), vertex(100.0, 0.0), vertex(0.0, 100.0)];
        let mut pieces = Vec::new();
        split_triangle(triangle, 30.0, &mut pieces);
        assert_eq!(pieces.len(), 3);
        let whole = area(&triangle);
        let total: f32 = pieces.iter().map(area).sum();
        assert!((whole - total).abs() < 1e-3);
        for piece in &pieces {
            assert!(area(piece) * whole >= 0.0, "a piece flipped its winding");
            for corner in piece {
                assert!(
                    corner.pos.y <= 30.0 + 1e-4 || piece.iter().all(|v| v.pos.y >= 30.0 - 1e-4)
                );
            }
        }
    }

    #[test]
    fn a_cut_that_misses_keeps_the_triangle() {
        let triangle = [vertex(0.0, 0.0), vertex(10.0, 0.0), vertex(0.0, 10.0)];
        let mut pieces = Vec::new();
        split_triangle(triangle, 50.0, &mut pieces);
        assert_eq!(pieces.len(), 1);
    }

    #[test]
    fn a_tall_card_fades_only_inside_the_band() {
        let mask = mask();
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(
            Rect::from_min_max(Pos2::new(10.0, 60.0), Pos2::new(190.0, 400.0)),
            Color32::WHITE,
        );
        let cut = cut_mesh(&mesh, &mask.cuts());
        assert!(cut.vertices.len() > mesh.vertices.len());
        // A vertex exists at the end of the band, so the card is whole below it.
        assert!(cut
            .vertices
            .iter()
            .any(|vertex| (vertex.pos.y - 140.0).abs() < 1e-3));
    }
}
