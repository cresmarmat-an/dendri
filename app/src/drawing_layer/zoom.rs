/*!
    Shows part of the screen larger: a frame around the part, the enlarged
    picture that grows out of it, and a faint beam that ties the two together.
*/

use dendri_agent::drawing::{Drawing, Figure};
use egui::epaint::RectShape;
use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind};

use super::canvas::{Canvas, Textures};
use crate::look::{color, contrasting};

/// Strength of the beam between the part and its picture.
const BEAM: f32 = 0.16;
/// Points of the edge around the frames, on each side.
const EDGE: f32 = 1.0;
/// Strength of that edge.
const EDGE_STRENGTH: f32 = 0.45;
/// Share of the reveal after which the beam comes in.
const BEAM_FROM: f32 = 0.5;

impl Canvas<'_> {
    /// Draws the enlarged part and returns the box around it.
    pub(super) fn enlarged(
        &self,
        drawing: &Drawing,
        from: [f32; 4],
        progress: f32,
        opacity: f32,
        textures: &mut Textures,
    ) -> Rect {
        let Figure::Picture { top_left, size, .. } = &drawing.figure else {
            return Rect::NOTHING;
        };
        let whole = Rect::from_min_max(
            self.spot(*top_left),
            self.spot([top_left[0] + size[0], top_left[1] + size[1]]),
        );
        let [left, top, right, bottom] = from;
        let source = Rect::from_min_max(self.spot([left, top]), self.spot([right, bottom]));
        // It starts as its own size and place, and eases out to where it goes.
        let eased = 1.0 - (1.0 - progress).powi(3);
        let now = source.lerp_towards(&whole, eased);
        let tint = drawing.style.color.map_or(self.defaults.line, color);
        let line = drawing.style.thickness.unwrap_or(self.defaults.thickness);
        let beam = ((progress - BEAM_FROM) / (1.0 - BEAM_FROM)).clamp(0.0, 1.0);
        if beam > 0.0 && tint.a() > 0 {
            let points = beam_between(source, now);
            self.painter.add(Shape::convex_polygon(
                points,
                tint.gamma_multiply(BEAM * beam * opacity),
                Stroke::NONE,
            ));
        }
        let corner = self.defaults.corner;
        if let Some(texture) = textures.get(self.painter, drawing) {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            self.painter.add(
                RectShape::filled(now, corner, Color32::WHITE.gamma_multiply(opacity))
                    .with_texture(texture.id(), uv),
            );
        }
        self.frame(
            source,
            corner.min(source.height() / 4.0),
            tint,
            line,
            opacity,
        );
        self.frame(now, corner, tint, line, opacity);
        now
    }

    fn frame(&self, rect: Rect, corner: f32, tint: Color32, line: f32, opacity: f32) {
        if tint.a() == 0 {
            return;
        }
        let edge = contrasting(tint).gamma_multiply(EDGE_STRENGTH * opacity);
        for (tint, width) in [
            (edge, line + EDGE * 2.0),
            (tint.gamma_multiply(opacity), line),
        ] {
            self.painter
                .rect_stroke(rect, corner, Stroke::new(width, tint), StrokeKind::Middle);
        }
    }
}

/** The four corners of the beam: the side of `from` that faces `to`, then the
side of `to` that faces back, clockwise so egui softens its edges. */
fn beam_between(from: Rect, to: Rect) -> Vec<Pos2> {
    let across = (to.left() - from.right()).max(from.left() - to.right());
    let down = (to.top() - from.bottom()).max(from.top() - to.bottom());
    if across >= down {
        let (near, far) = if to.left() >= from.right() {
            (from, to)
        } else {
            (to, from)
        };
        vec![
            near.right_top(),
            far.left_top(),
            far.left_bottom(),
            near.right_bottom(),
        ]
    } else {
        let (near, far) = if to.top() >= from.bottom() {
            (from, to)
        } else {
            (to, from)
        };
        vec![
            near.left_bottom(),
            near.right_bottom(),
            far.right_top(),
            far.left_top(),
        ]
    }
}
