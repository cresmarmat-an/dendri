/*!
    Paints drawings on a clear window: lines with round ends and arrow heads,
    fills of any outline, writing on a note or bare, and pictures. A thin edge
    in the opposite tone goes under every line, so it reads over anything.
    `spotlight` darkens around what stays bright, `inside` puts words in the
    middle of shapes and lines, and `zoom` shows part of the screen larger.
*/

use std::collections::HashMap;
use std::sync::Arc;

use dendri_agent::drawing::{
    Backdrop, Drawing, Figure, Side, Spot, Style, HEAD, HEAD_SPREAD, USUAL_TEXT,
};
use dendri_desktop::ScreenRect;
use egui::epaint::{Mesh, TextShape, Vertex};
use egui::{
    Align2, Color32, ColorImage, FontId, Galley, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, VertexBuffers};

use super::reveal::{drawn_part, strokes};
use super::spotlight::Darkness;
use crate::look::{color, contrasting};

/// Points of the edge under a line, on each side.
const EDGE: f32 = 1.2;
/// Strength of that edge.
const EDGE_STRENGTH: f32 = 0.45;
/// Dash and gap lengths, as shares of the line's thickness and in points beside that.
const DASH: (f32, f32) = (2.0, 5.0);
const GAP: (f32, f32) = (1.6, 4.0);
/// Share of a drawing's reveal after which its fill and label come in.
const FILL_FROM: f32 = 0.7;
/// Widest writing before it wraps, as a share of the screen.
const WIDEST_TEXT: f32 = 0.6;
/// Cosine of the turn from which a line counts as going back the way it came.
const CUSP: f32 = -0.87;
/// Space around writing on a note, as shares of its height.
pub(super) const NOTE_PADDING: Vec2 = Vec2::new(0.6, 0.3);
/// Offsets of the edge around bare letters, in directions around each.
const HALO_DIRECTIONS: usize = 8;
/// How far the rings of a pulse travel, in points, and how strong they start.
const PULSE_REACH: f32 = 22.0;
const PULSE_STRENGTH: f32 = 0.7;
/// How far the line around a filled shape goes from its fill toward the color that stands out on it.
const DEEPER: f32 = 0.35;
/// Points along the round end of a see-through line.
const ROUND_STEPS: usize = 8;

/// The user's colors and sizes for what a drawing leaves open.
#[derive(Debug, Clone, PartialEq)]
pub struct Defaults {
    pub line: Color32,
    pub note_ink: Color32,
    pub note_fill: Color32,
    pub thickness: f32,
    pub label_size: f32,
    pub label_gap: f32,
    pub corner: f32,
    /// See-through color inside the box around what Dendri is about to use.
    pub hint_fill: f32,
}

/// One drawing and how much of it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub drawing: Arc<Drawing>,
    /// 0 to 1, how much of it is drawn.
    pub progress: f32,
    pub opacity: f32,
    /// 0 to 1, how far the ring of its pulse has traveled; `None` while it does not pulse.
    pub pulse: Option<f32>,
}

/// Pictures handed to the graphics card.
#[derive(Default)]
pub struct Textures {
    /// Pictures and enlarged parts of the screen, by drawing.
    pictures: HashMap<u64, TextureHandle>,
    /// What is dark around the spotlights.
    darkness: Option<Darkness>,
}

impl Textures {
    /// Lets go of pictures no longer drawn.
    pub fn keep_only(&mut self, items: &[Item]) {
        self.pictures
            .retain(|id, _| items.iter().any(|item| item.drawing.id == *id));
    }

    pub(super) fn get(&mut self, painter: &Painter, drawing: &Drawing) -> Option<&TextureHandle> {
        let Figure::Picture { picture, .. } = &drawing.figure else {
            return None;
        };
        Some(self.pictures.entry(drawing.id).or_insert_with(|| {
            let size = [picture.width as usize, picture.height as usize];
            let pixels = ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
            painter.ctx().load_texture(
                format!("drawing-{}", drawing.id),
                pixels,
                TextureOptions::LINEAR,
            )
        }))
    }
}

/// Where drawings land: the display the window covers and how sharp it is.
pub struct Canvas<'a> {
    pub painter: &'a Painter,
    pub defaults: &'a Defaults,
    pub area: ScreenRect,
    pub pixels_per_point: f32,
}

impl Canvas<'_> {
    pub fn draw(&self, items: &[Item], textures: &mut Textures) {
        self.darken(items, &mut textures.darkness);
        for item in items {
            self.item(item, textures);
        }
        textures.keep_only(items);
    }

    /// Where a screen pixel is in the window.
    pub fn spot(&self, [x, y]: Spot) -> Pos2 {
        let scale = self.pixels_per_point.max(f32::EPSILON);
        Pos2::new(
            (x - self.area.x as f32) / scale,
            (y - self.area.y as f32) / scale,
        )
    }

    /// The screen pixel under a point of the window.
    pub fn pixels(&self, at: Pos2) -> Spot {
        [
            self.area.x as f32 + at.x * self.pixels_per_point,
            self.area.y as f32 + at.y * self.pixels_per_point,
        ]
    }

    /// Paints one drawing over what is there.
    pub fn item(&self, item: &Item, textures: &mut Textures) {
        let drawing = &*item.drawing;
        let opacity = item.opacity * drawing.style.opacity;
        if opacity <= 0.0 || item.progress <= 0.0 {
            return;
        }
        // The fill and the label come in while the last of the line is drawn.
        let late = ((item.progress - FILL_FROM) / (1.0 - FILL_FROM)).clamp(0.0, 1.0);
        let around = match &drawing.figure {
            Figure::Lines(_) => self.lines(drawing, item.progress, late, opacity),
            Figure::Text { at, text } => {
                self.writing(self.spot(*at), text, item.progress, opacity, &drawing.style);
                return;
            }
            Figure::Picture {
                zoomed_from: Some(from),
                ..
            } => self.enlarged(drawing, *from, item.progress, opacity, textures),
            Figure::Picture { top_left, size, .. } => {
                let start = self.spot(*top_left);
                let end = self.spot([top_left[0] + size[0], top_left[1] + size[1]]);
                let rect = Rect::from_two_pos(start, end);
                if let Some(texture) = textures.get(self.painter, drawing) {
                    self.painter.image(
                        texture.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE.gamma_multiply(opacity * item.progress),
                    );
                }
                rect
            }
        };
        if let Some(phase) = item.pulse.filter(|_| item.progress >= 1.0) {
            self.pulse(drawing, phase, opacity);
        }
        if !drawing.inside.is_empty() && late > 0.0 {
            self.inside(drawing, opacity * late);
        }
        if !drawing.label.is_empty() && late > 0.0 {
            self.label(drawing, around, opacity * late);
        }
    }

    /// The color inside a drawing: its own, a note's under words, or the faint one of a hint.
    pub(super) fn fill_of(&self, drawing: &Drawing) -> Option<Color32> {
        let style = &drawing.style;
        let note = style.note_fill.then_some(self.defaults.note_fill);
        style.fill.map(color).or(note).or_else(|| {
            let tint = style.color.map_or(self.defaults.line, color);
            drawing
                .hint
                .then(|| tint.gamma_multiply(self.defaults.hint_fill))
        })
    }

    /** The color of a drawing's lines: its own, else the user's. A shape with
    words on a fill of its own gets a deeper tone of that fill, since the user's
    color may clash with it. */
    fn line_of(&self, drawing: &Drawing) -> Color32 {
        let style = &drawing.style;
        let own = style.color.map(color);
        let deeper = || {
            let fill = color(style.fill.filter(|_| !drawing.inside.is_empty())?);
            Some(fill.lerp_to_gamma(contrasting(fill), DEEPER))
        };
        own.or_else(deeper).unwrap_or(self.defaults.line)
    }

    /// A ring that leaves the drawing's outline and fades on its way out.
    fn pulse(&self, drawing: &Drawing, phase: f32, opacity: f32) {
        let style = &drawing.style;
        let line = self.line_of(drawing);
        // A drawing without a line of its own, such as a marker, pulses in its fill's color.
        let tint = if line.a() > 0 {
            line
        } else {
            self.fill_of(drawing).unwrap_or(self.defaults.line)
        };
        let [red, green, blue, _] = tint.to_srgba_unmultiplied();
        let strength = PULSE_STRENGTH * (1.0 - phase) * opacity;
        let thickness = style.thickness.unwrap_or(self.defaults.thickness);
        let ring = Stroke::new(
            thickness,
            Color32::from_rgb(red, green, blue).gamma_multiply(strength),
        );
        let [left, top, right, bottom] = drawing.bounds();
        let around = Rect::from_two_pos(self.spot([left, top]), self.spot([right, bottom]));
        let reach = thickness + PULSE_REACH * phase;
        let outline = match &drawing.figure {
            Figure::Lines(lines) => lines.iter().find(|line| line.closed),
            _ => None,
        };
        if let Some(line) = outline {
            // The outline itself, grown from its middle.
            let grown =
                Vec2::splat(1.0) + Vec2::splat(reach * 2.0) / around.size().max(Vec2::splat(1.0));
            let points = line
                .points
                .iter()
                .map(|spot| around.center() + (self.spot(*spot) - around.center()) * grown)
                .collect();
            self.painter.add(Shape::closed_line(points, ring));
        } else {
            let around = around.expand(reach);
            let corner = (around.size().min_elem() / 2.0).min(PULSE_REACH);
            self.painter
                .rect_stroke(around, corner, ring, StrokeKind::Middle);
        }
    }

    /// Draws the strokes so far and returns the box around all of them.
    fn lines(&self, drawing: &Drawing, progress: f32, late: f32, opacity: f32) -> Rect {
        let Figure::Lines(lines) = &drawing.figure else {
            return Rect::NOTHING;
        };
        let style = &drawing.style;
        let tint = self.line_of(drawing);
        let thickness = style.thickness.unwrap_or(self.defaults.thickness);
        let whole = strokes(drawing);
        let fill = self.fill_of(drawing);
        if let Some(fill) = fill.filter(|fill| fill.a() > 0 && late > 0.0) {
            // An open line has no inside of its own, unless the drawing is made only of them.
            let any_closed = lines.iter().any(|line| line.closed);
            let outlines: Vec<Vec<Pos2>> = lines
                .iter()
                .filter(|line| line.closed || (!any_closed && !line.arrow_start && !line.arrow_end))
                .map(|line| line.points.iter().map(|point| self.spot(*point)).collect())
                .collect();
            self.fill(&outlines, fill.gamma_multiply(opacity * late));
        }
        let part = drawn_part(&whole, progress);
        let heads: Vec<(bool, bool)> = lines
            .iter()
            .map(|line| (line.arrow_start, line.arrow_end))
            .collect();
        let reached = part.len();
        if tint.a() > 0 {
            let edge = contrasting(tint).gamma_multiply(EDGE_STRENGTH);
            // Under a see-through line the edge would only muddy its color.
            let edge = (opacity * f32::from(tint.a()) >= f32::from(u8::MAX))
                .then_some((edge, thickness + EDGE * 2.0));
            for (tint, width) in edge.into_iter().chain([(tint, thickness)]) {
                for (index, points) in part.iter().enumerate() {
                    let points: Vec<Pos2> = points.iter().map(|point| self.spot(*point)).collect();
                    let whole = index + 1 < reached || progress >= 1.0;
                    let stroke = Stroke::new(width, tint.gamma_multiply(opacity));
                    self.stroke(
                        &points,
                        heads[index],
                        whole && lines[index].closed,
                        stroke,
                        thickness,
                        style.dashed,
                    );
                }
            }
        }
        let mut around = Rect::NOTHING;
        for point in whole.iter().flatten() {
            around.extend_with(self.spot(*point));
        }
        around.expand(thickness / 2.0)
    }

    fn stroke(
        &self,
        points: &[Pos2],
        (at_start, at_end): (bool, bool),
        closed: bool,
        stroke: Stroke,
        thickness: f32,
        dashed: bool,
    ) {
        if points.len() < 2 {
            return;
        }
        let grown = stroke.width - thickness;
        let reach = thickness * HEAD.0 + HEAD.1;
        let mut line = points.to_vec();
        if at_end {
            self.head(&mut line, reach, grown, stroke.color);
        }
        if at_start {
            line.reverse();
            self.head(&mut line, reach, grown, stroke.color);
            line.reverse();
        }
        if line.len() < 2 {
            return;
        }
        if dashed {
            let dash = thickness * DASH.0 + DASH.1;
            let gap = thickness * GAP.0 + GAP.1;
            self.painter
                .extend(Shape::dashed_line(&line, stroke, dash, gap));
            return;
        }
        let solid = stroke.color.a() == u8::MAX;
        let round = solid || grown > 0.0;
        let pieces = split_at_cusps(&line);
        let seam_turns_back = match line.as_slice() {
            [start, second, .., before, _] => turns_back(*before, *start, *second),
            _ => true,
        };
        if closed && pieces.len() == 1 && !seam_turns_back {
            // The repeated start only served the pen.
            line.pop();
            self.painter.add(Shape::closed_line(line, stroke));
            return;
        }
        // Round ends, unless they would show through a see-through line.
        let last = pieces.len() - 1;
        for (index, piece) in pieces.into_iter().enumerate() {
            // Where a line turns back on itself, one round end serves both pieces.
            let ends = [
                (index == 0 && !at_start, piece.first(), piece.get(1)),
                (
                    index < last || !at_end,
                    piece.last(),
                    piece.iter().rev().nth(1),
                ),
            ];
            for (bare, end, before) in ends {
                let (true, Some(end), Some(before)) = (bare && round, end, before) else {
                    continue;
                };
                if solid {
                    self.painter
                        .circle_filled(*end, stroke.width / 2.0, stroke.color);
                } else {
                    self.half_round(*end, (*end - *before).normalized(), stroke);
                }
            }
            self.painter.add(Shape::line(piece, stroke));
        }
    }

    /** The round end of a see-through line: only the half beyond it, because
    what lies over the line itself would be painted twice and show darker. */
    fn half_round(&self, end: Pos2, ahead: Vec2, stroke: Stroke) {
        if ahead == Vec2::ZERO {
            return;
        }
        let start = ahead.angle() - std::f32::consts::FRAC_PI_2;
        let points = (0..=ROUND_STEPS)
            .map(|step| {
                let turn = start + std::f32::consts::PI * step as f32 / ROUND_STEPS as f32;
                end + Vec2::angled(turn) * (stroke.width / 2.0)
            })
            .collect();
        self.painter
            .add(Shape::convex_polygon(points, stroke.color, Stroke::NONE));
    }

    /// Puts an arrow head on the end of `line` and shortens the line to its base.
    fn head(&self, line: &mut Vec<Pos2>, reach: f32, grown: f32, tint: Color32) {
        let Some(tip) = line.last().copied() else {
            return;
        };
        // Look back a head's length along the line, so a curved arrow points the way it arrives.
        let mut base = tip;
        while let Some(point) = line.pop() {
            base = point;
            if point.distance(tip) >= reach * 0.8 || line.is_empty() {
                break;
            }
        }
        let along = (tip - base).normalized();
        if along == Vec2::ZERO {
            line.push(base);
            return;
        }
        let reach = reach.min(tip.distance(base).max(reach * 0.5));
        let foot = tip - along * reach;
        let side = along.rot90() * reach * HEAD_SPREAD;
        line.push(base);
        if base.distance(tip) > reach * 0.8 {
            line.push(tip - along * reach * 0.8);
        }
        let mut corners = vec![
            tip + along * grown,
            foot + side + (side.normalized() - along) * grown,
            foot - side - (side.normalized() + along) * grown,
        ];
        // egui softens the edges of a shape whose corners go clockwise.
        if (corners[1] - corners[0])
            .rot90()
            .dot(corners[2] - corners[0])
            < 0.0
        {
            corners.reverse();
        }
        self.painter
            .add(Shape::convex_polygon(corners, tint, Stroke::NONE));
    }

    /// Fills everything inside `outlines`, self-crossing ones included.
    fn fill(&self, outlines: &[Vec<Pos2>], tint: Color32) {
        let mut path = Path::builder();
        for outline in outlines.iter().filter(|outline| outline.len() > 2) {
            for (index, spot) in outline.iter().enumerate() {
                let spot = point(spot.x, spot.y);
                if index == 0 {
                    path.begin(spot);
                } else {
                    path.line_to(spot);
                }
            }
            path.close();
        }
        let mut buffers: VertexBuffers<Vertex, u32> = VertexBuffers::new();
        let options = FillOptions::default().with_fill_rule(FillRule::NonZero);
        let filled = FillTessellator::new().tessellate_path(
            &path.build(),
            &options,
            &mut BuffersBuilder::new(&mut buffers, |vertex: lyon_tessellation::FillVertex<'_>| {
                let [x, y] = vertex.position().to_array();
                Vertex {
                    pos: Pos2::new(x, y),
                    uv: egui::epaint::WHITE_UV,
                    color: tint,
                }
            }),
        );
        if let Err(error) = filled {
            tracing::debug!(?error, "a drawing could not be filled");
            return;
        }
        self.painter.add(Shape::mesh(Mesh {
            indices: buffers.indices,
            vertices: buffers.vertices,
            ..Mesh::default()
        }));
    }

    /// The color of writing and what is behind it.
    pub(super) fn text_colors(&self, style: &Style, own_color: bool) -> (Color32, Option<Color32>) {
        let chosen = style.color.map(color).filter(|_| own_color);
        match style.backdrop {
            Backdrop::Clear => (chosen.unwrap_or(self.defaults.line), None),
            Backdrop::Color(behind) => {
                let behind = color(behind);
                (chosen.unwrap_or_else(|| contrasting(behind)), Some(behind))
            }
            // Letters in a color of their own get a note they can be read on.
            Backdrop::Note => match chosen {
                Some(chosen) => (chosen, Some(contrasting(chosen).gamma_multiply(0.94))),
                None => (self.defaults.note_ink, Some(self.defaults.note_fill)),
            },
        }
    }

    pub(super) fn galley(&self, text: &str, size: f32, tint: Color32) -> Arc<Galley> {
        let widest = self.painter.clip_rect().width() * WIDEST_TEXT;
        self.painter
            .layout(text.to_owned(), FontId::proportional(size), tint, widest)
    }

    fn writing(&self, at: Pos2, text: &str, progress: f32, opacity: f32, style: &Style) {
        let size = style.text_size.unwrap_or(USUAL_TEXT);
        let (ink, behind) = self.text_colors(style, true);
        let whole = self.galley(text, size, ink);
        let letters = text.chars().count();
        let written = (letters as f32 * progress).ceil() as usize;
        let galley = if written < letters {
            self.galley(&text.chars().take(written).collect::<String>(), size, ink)
        } else {
            Arc::clone(&whole)
        };
        // The note is as large as the finished words from the start, so it does not grow with them.
        self.note(at, whole.size(), galley, (ink, behind), size, opacity);
    }

    /// The words beside a shape: above it, or at the tail of an arrow.
    fn label(&self, drawing: &Drawing, around: Rect, opacity: f32) {
        let style = &drawing.style;
        let size = style.text_size.unwrap_or(self.defaults.label_size);
        let colors = self.text_colors(style, false);
        let galley = self.galley(&drawing.label, size, colors.0);
        let padding = NOTE_PADDING * size;
        let full = galley.size() + padding * 2.0;
        let gap = self.defaults.label_gap;
        let place = match tail(drawing) {
            Some((start, toward)) => {
                let (start, toward) = (self.spot(start), self.spot(toward));
                let away = (start - toward).normalized();
                // Far enough that the note's edge, not its middle, is a gap from the tail.
                let half = full / 2.0;
                let reach =
                    (half.x / away.x.abs().max(0.001)).min(half.y / away.y.abs().max(0.001));
                Rect::from_center_size(start + away * (reach + gap), full)
            }
            None => match drawing.label_side {
                Side::Above => {
                    Align2::LEFT_BOTTOM.anchor_size(around.left_top() - Vec2::new(0.0, gap), full)
                }
                Side::Right => Align2::LEFT_CENTER
                    .anchor_size(around.right_center() + Vec2::new(gap, 0.0), full),
                Side::Below => Align2::CENTER_TOP
                    .anchor_size(around.center_bottom() + Vec2::new(0.0, gap), full),
            },
        };
        let screen = self.painter.clip_rect();
        let place = if place.top() < screen.top() {
            Align2::LEFT_TOP.anchor_size(around.left_bottom() + Vec2::new(0.0, gap), full)
        } else if drawing.label_side == Side::Right && place.right() > screen.right() {
            Align2::RIGHT_CENTER.anchor_size(around.left_center() - Vec2::new(gap, 0.0), full)
        } else {
            place
        };
        let place = kept_inside(place, screen);
        let words = galley.size();
        self.note(place.min + padding, words, galley, colors, size, opacity);
    }

    /// Letters at `at` on their note, or with a thin edge when they have none.
    pub(super) fn note(
        &self,
        at: Pos2,
        size: Vec2,
        galley: Arc<Galley>,
        (ink, behind): (Color32, Option<Color32>),
        letter: f32,
        opacity: f32,
    ) {
        if let Some(behind) = behind {
            let rect = Rect::from_min_size(at, size).expand2(NOTE_PADDING * letter);
            let corner = self.defaults.corner.max(letter * 0.3);
            self.painter
                .rect_filled(rect, corner, behind.gamma_multiply(opacity));
            self.painter.rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, contrasting(behind).gamma_multiply(opacity * 0.18)),
                StrokeKind::Inside,
            );
        } else {
            self.halo(at, &galley, ink, letter, opacity);
        }
        self.letters(at, galley, ink, opacity);
    }

    /// A thin edge around bare letters, so they read over anything.
    pub(super) fn halo(
        &self,
        at: Pos2,
        galley: &Arc<Galley>,
        ink: Color32,
        letter: f32,
        opacity: f32,
    ) {
        let edge = contrasting(ink).gamma_multiply(opacity * 0.8);
        let width = (letter * 0.05).clamp(1.0, 3.0);
        for step in 0..HALO_DIRECTIONS {
            let turn = std::f32::consts::TAU * step as f32 / HALO_DIRECTIONS as f32;
            let mut shape =
                TextShape::new(at + Vec2::angled(turn) * width, Arc::clone(galley), edge);
            shape.override_text_color = Some(edge);
            self.painter.add(shape);
        }
    }

    pub(super) fn letters(&self, at: Pos2, galley: Arc<Galley>, ink: Color32, opacity: f32) {
        let mut shape = TextShape::new(at, galley, ink);
        shape.override_text_color = Some(ink.gamma_multiply(opacity));
        self.painter.add(shape);
    }
}

/// Whether a line going from `before` through `at` to `next` goes back the way it came.
fn turns_back(before: Pos2, at: Pos2, next: Pos2) -> bool {
    (at - before).normalized().dot((next - at).normalized()) < CUSP
}

/** Splits a line where it all but turns back on itself, such as at the top of
a heart. One stroke through such a point would shoot far past it. */
fn split_at_cusps(line: &[Pos2]) -> Vec<Vec<Pos2>> {
    let mut pieces = Vec::new();
    let mut piece: Vec<Pos2> = line.first().copied().into_iter().collect();
    for (index, point) in line.iter().enumerate().skip(1) {
        piece.push(*point);
        let cusp = line
            .get(index + 1)
            .is_some_and(|next| turns_back(line[index - 1], *point, *next));
        if cusp {
            pieces.push(std::mem::replace(&mut piece, vec![*point]));
        }
    }
    pieces.push(piece);
    pieces
}

/// Where an arrow starts and the point after that; nothing for other drawings.
fn tail(drawing: &Drawing) -> Option<(Spot, Spot)> {
    let Figure::Lines(lines) = &drawing.figure else {
        return None;
    };
    let line = lines.iter().find(|line| line.arrow_end)?;
    Some((*line.points.first()?, *line.points.get(1)?))
}

/// `rect` moved just far enough to be on the screen.
pub(super) fn kept_inside(rect: Rect, screen: Rect) -> Rect {
    let by =
        |start: f32, end: f32, from: f32, to: f32| (from - start).max(0.0) + (to - end).min(0.0);
    rect.translate(Vec2::new(
        by(rect.left(), rect.right(), screen.left(), screen.right()),
        by(rect.top(), rect.bottom(), screen.top(), screen.bottom()),
    ))
}

#[cfg(test)]
mod tests {
    use dendri_agent::drawing::{read_item, Picture, Surface};
    use dendri_desktop::controls::Controls;
    use egui::Pos2;
    use serde_json::{json, Value};

    use super::*;

    const SIZE: [i32; 2] = [1200, 760];
    /// Drawings other ones are joined to, and the boxes around them.
    const NAMED: [(&str, [f32; 4]); 3] = [
        ("app", [80.0, 120.0, 260.0, 200.0]),
        ("store", [480.0, 60.0, 620.0, 170.0]),
        ("web", [470.0, 260.0, 650.0, 380.0]),
    ];

    fn read(item: Value) -> Arc<Drawing> {
        let controls = Controls::default();
        let surface = Surface {
            display: area(),
            ratio: 1.0,
            scale: 1.0,
            controls: &controls,
            look_closer: &|area| {
                let (width, height) = (area.width as u32, area.height as u32);
                let page = image::RgbaImage::from_fn(width, height, |x, y| {
                    let line = y % 12 < 3 && x % 40 < 31;
                    image::Rgba(if line { [90, 96, 110, 255] } else { [255; 4] })
                });
                Ok(Picture::from(page))
            },
            drawn: &|name| {
                let (_, place) = NAMED.iter().find(|(known, _)| *known == name)?;
                Some(*place)
            },
        };
        Arc::new(read_item(&item, &surface).unwrap_or_else(|error| panic!("{item}: {error}")))
    }

    fn area() -> ScreenRect {
        ScreenRect {
            x: 0,
            y: 0,
            width: SIZE[0],
            height: SIZE[1],
        }
    }

    fn defaults() -> Defaults {
        let theme = dendri_core::Theme::built_in(dendri_core::Shade::Light);
        Defaults {
            line: color(theme.palette.accent),
            note_ink: color(theme.palette.accent_ink),
            note_fill: color(theme.palette.accent),
            thickness: theme.pointer.line_width,
            label_size: theme.type_scale.body,
            label_gap: theme.pointer.label_gap,
            corner: theme.radius.control,
            hint_fill: theme.pointer.hint_fill,
        }
    }

    /// Draws items over `background` and returns the picture.
    fn picture(items: &[Item], background: [u8; 4]) -> image::RgbaImage {
        let ctx = egui::Context::default();
        crate::look::Look::built_in(dendri_core::Shade::Light).apply(&ctx);
        let mut renderer = crate::software_render::SoftwareRenderer::default();
        let mut textures = Textures::default();
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(SIZE[0] as f32, SIZE[1] as f32),
            )),
            ..Default::default()
        };
        let defaults = defaults();
        let mut drawn = None;
        // The fonts are ready from the second frame on.
        for _ in 0..2 {
            let mut output = ctx.run_ui(input(), |ui| {
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                Canvas {
                    painter: &painter,
                    defaults: &defaults,
                    area: area(),
                    pixels_per_point: 1.0,
                }
                .draw(items, &mut textures);
            });
            renderer.update(&output.textures_delta);
            output.textures_delta.clear();
            let shapes = ctx.tessellate(output.shapes, 1.0);
            drawn = Some(renderer.render(&shapes, 1.0, SIZE[0] as u32, SIZE[1] as u32, background));
        }
        drawn.expect("two frames were drawn")
    }

    fn whole(drawing: Arc<Drawing>) -> Item {
        Item {
            drawing,
            progress: 1.0,
            opacity: 1.0,
            pulse: None,
        }
    }

    const WHITE: [u8; 4] = [255; 4];

    #[test]
    fn a_line_has_its_own_color_and_thickness_and_leaves_the_rest_clear() {
        let line = read(json!({
            "shape": "line", "x": 100, "y": 100, "to_x": 300, "to_y": 100, "color": "red", "thickness": 20
        }));
        let picture = picture(&[whole(line)], WHITE);
        assert_eq!(picture.get_pixel(200, 100).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(200, 108).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(200, 120).0, WHITE);
        assert_eq!(picture.get_pixel(600, 400).0, WHITE);
    }

    #[test]
    fn a_fill_stays_inside_an_outline_that_bends_inward() {
        let star = read(json!({
            "shape": "star", "x": 100, "y": 100, "width": 200, "height": 200,
            "color": "none", "fill": "blue", "fill_opacity": 1
        }));
        let picture = picture(&[whole(star)], WHITE);
        assert_eq!(picture.get_pixel(200, 200).0, [0, 0, 255, 255]);
        assert_eq!(picture.get_pixel(110, 110).0, WHITE, "outside a point");
        assert_eq!(picture.get_pixel(200, 295).0, WHITE, "between two points");
    }

    #[test]
    fn a_line_is_split_only_where_it_turns_back() {
        let at = |x: f32, y: f32| Pos2::new(x, y);
        let corner = [at(0.0, 0.0), at(10.0, 0.0), at(10.0, 10.0)];
        assert_eq!(split_at_cusps(&corner), [corner.to_vec()]);
        let cusp = [at(0.0, 0.0), at(0.0, 10.0), at(1.0, 0.0), at(5.0, 0.0)];
        assert_eq!(
            split_at_cusps(&cusp),
            [cusp[..2].to_vec(), cusp[1..].to_vec()]
        );
    }

    #[test]
    fn half_a_line_is_drawn_halfway() {
        let line = read(json!({
            "shape": "line", "x": 100, "y": 100, "to_x": 300, "to_y": 100, "color": "red", "thickness": 10
        }));
        let half = Item {
            progress: 0.5,
            ..whole(line)
        };
        let picture = picture(&[half], WHITE);
        assert_eq!(picture.get_pixel(150, 100).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(250, 100).0, WHITE);
    }

    #[test]
    fn nothing_is_painted_for_a_drawing_that_faded_out() {
        let line = read(json!({ "shape": "circle", "x": 1, "y": 1, "width": 90, "height": 90 }));
        let gone = Item {
            opacity: 0.0,
            ..whole(line)
        };
        assert!(picture(&[gone], WHITE)
            .pixels()
            .all(|pixel| pixel.0 == WHITE));
    }

    #[test]
    fn a_closed_line_is_painted_evenly_where_it_joins_up() {
        let circle = read(json!({
            "shape": "circle", "x": 100, "y": 100, "width": 300, "height": 200, "color": "red", "thickness": 5
        }));
        let picture = picture(&[whole(circle)], WHITE);
        // The line starts and ends at the right; the left side has nothing to join.
        for down in 0..10 {
            for along in 0..12 {
                let seam = picture.get_pixel(405 - along, 200 + down).0;
                let plain = picture.get_pixel(94 + along, 200 + down).0;
                for (seam, plain) in seam.into_iter().zip(plain) {
                    assert!(seam.abs_diff(plain) < 24, "a mark at {along}, {down}");
                }
            }
        }
    }

    #[test]
    fn the_end_of_a_line_has_no_darker_edge_than_its_side() {
        let line = read(json!({
            "shape": "line", "x": 100, "y": 100, "to_x": 300, "to_y": 100, "color": "red", "thickness": 20
        }));
        let picture = picture(&[whole(line)], WHITE);
        let darkest = |xs: std::ops::Range<u32>| {
            xs.flat_map(|x| (86..90).map(move |y| (x, y)))
                .map(|(x, y)| {
                    let [red, green, blue, _] = picture.get_pixel(x, y).0;
                    u32::from(red) + u32::from(green) + u32::from(blue)
                })
                .min()
        };
        let (side, end) = (darkest(150..160), darkest(100..110));
        assert!(
            end.zip(side).is_some_and(|(end, side)| end + 30 >= side),
            "{end:?} against {side:?}"
        );
    }

    #[test]
    fn a_spotlight_darkens_only_what_is_around_it() {
        let spot =
            read(json!({ "shape": "spotlight", "x": 300, "y": 200, "width": 200, "height": 100 }));
        let picture = picture(&[whole(spot)], WHITE);
        assert_eq!(picture.get_pixel(400, 250).0, WHITE);
        let [dark, ..] = picture.get_pixel(900, 600).0;
        assert!((95..110).contains(&dark), "{dark}");
    }

    #[test]
    fn words_inside_a_shape_never_leave_it() {
        let diamond = read(json!({
            "shape": "diamond", "x": 100, "y": 100, "width": 160, "height": 120,
            "inside": "Is the payment approved by the bank?", "fill": "white", "color": "none"
        }));
        let picture = picture(&[whole(diamond)], [0, 0, 255, 255]);
        let outside =
            |x: f32, y: f32| ((x - 180.0) / 80.0).abs() + ((y - 160.0) / 60.0).abs() > 1.05;
        for (x, y, pixel) in picture.enumerate_pixels() {
            if outside(x as f32, y as f32) {
                assert_eq!(pixel.0, [0, 0, 255, 255], "ink at {x}, {y}");
            }
        }
        assert!(
            picture.pixels().any(|pixel| pixel.0[2] < 90),
            "the words are there"
        );
    }

    #[test]
    fn a_pulse_shows_beyond_the_drawing_and_fades() {
        let circle = read(
            json!({ "shape": "circle", "x": 100, "y": 100, "width": 60, "height": 60, "pulse": true }),
        );
        let ink_outside = |phase| {
            let item = Item {
                pulse: phase,
                ..whole(Arc::clone(&circle))
            };
            picture(&[item], WHITE)
                .enumerate_pixels()
                .filter(|(x, y, pixel)| (*x < 95 || *y < 95) && pixel.0 != WHITE)
                .count()
        };
        assert_eq!(ink_outside(None), 0);
        assert!(ink_outside(Some(0.5)) > 0);
        assert_eq!(ink_outside(Some(1.0)), 0);
    }

    /** Draws the tools for explaining and for diagrams, as pictures to look
    over by eye. Run it like `draw_one_of_everything_for_a_look`. */
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_the_explaining_tools_for_a_look() {
        let Some(out) = std::env::var_os("DENDRI_SNAPSHOT_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(&out).expect("the picture folder can be made");
        let numbered = |mut item: Arc<Drawing>, id: u64| {
            Arc::make_mut(&mut item).id = id;
            whole(item)
        };
        let diagram = [
            json!({ "shape": "rounded_box", "name": "app", "x": 80, "y": 120, "width": 180, "height": 80, "inside": "Phone app" }),
            json!({ "shape": "cylinder", "name": "store", "x": 480, "y": 60, "width": 140, "height": 110, "inside": "Orders", "fill": "teal" }),
            json!({ "shape": "cloud", "name": "web", "x": 470, "y": 260, "width": 180, "height": 120, "inside": "Payment service", "fill": "light blue", "color": "steelblue" }),
            json!({ "shape": "connector", "from": "app", "to": "store", "inside": "saves" }),
            json!({ "shape": "connector", "from": "app", "to": "web", "color": "orange", "dashed": true }),
            json!({ "shape": "arrow", "from": "store", "to": "web", "color": "green" }),
            json!({ "shape": "diamond", "x": 800, "y": 90, "width": 200, "height": 130, "inside": "Is it paid?", "fill": "gold" }),
            json!({ "shape": "star", "x": 820, "y": 270, "width": 120, "height": 120, "rotate": 20, "fill": "gold", "color": "orange", "pulse": true }),
            json!({ "shape": "bracket", "x": 80, "y": 440, "width": 300, "height": 60, "text": "All of this is new", "color": "crimson" }),
            json!({ "shape": "bracket", "x": 460, "y": 440, "width": 60, "height": 180, "text": "Six rows", "color": "purple" }),
            json!({ "shape": "measure", "x": 80, "y": 620, "to_x": 380, "to_y": 620 }),
            json!({ "shape": "step", "x": 700, "y": 460, "inside": 1, "text": "Open the menu" }),
            json!({ "shape": "step", "x": 700, "y": 510, "inside": 2, "text": "Choose Export", "fill": "green" }),
            json!({ "shape": "step", "x": 1180, "y": 560, "inside": 12, "text": "Near the edge" }),
            json!({ "shape": "marker", "x": 700, "y": 600, "width": 260, "height": 26 }),
            json!({ "shape": "marker", "x": 700, "y": 640, "width": 260, "height": 26, "color": "hotpink" }),
        ];
        let mut diagram: Vec<Item> = diagram
            .into_iter()
            .zip(1..)
            .map(|(item, id)| numbered(read(item), id))
            .collect();
        for item in &mut diagram {
            item.pulse = item.drawing.style.pulse.then_some(0.45);
        }
        let explaining = [
            json!({ "shape": "spotlight", "x": 120, "y": 120, "width": 260, "height": 120 }),
            json!({ "shape": "spotlight", "x": 300, "y": 200, "width": 200, "height": 140, "color": "gold" }),
            json!({ "shape": "zoom", "x": 420, "y": 480, "width": 160, "height": 70, "times": 3, "text": "Three times as large" }),
        ]
        .into_iter()
        .zip(1..)
        .map(|(item, id)| numbered(read(item), id))
        .collect::<Vec<_>>();
        for (name, items) in [("diagram", &diagram), ("explaining", &explaining)] {
            for (tone, background) in [("light", [250, 250, 252, 255]), ("dark", [30, 30, 36, 255])]
            {
                picture(items, background)
                    .save(out.join(format!("{name}-{tone}.png")))
                    .expect("the picture is saved");
            }
        }
    }

    /** Draws one of everything on white and on dark, as pictures to look over
    by eye. Run it with `DENDRI_SNAPSHOT_DIR` set to a folder and `--ignored`. */
    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_one_of_everything_for_a_look() {
        let Some(out) = std::env::var_os("DENDRI_SNAPSHOT_DIR").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(&out).expect("the picture folder can be made");
        let mut items = Vec::new();
        let around = [
            "box",
            "rounded_box",
            "circle",
            "triangle",
            "diamond",
            "hexagon",
            "star",
            "heart",
            "speech_bubble",
            "check",
            "cross",
            "underline",
            "scribble",
        ];
        let colors = [
            "red", "orange", "gold", "green", "teal", "blue", "purple", "hotpink",
        ];
        for (index, shape) in around.iter().enumerate() {
            let (column, row) = (index % 7, index / 7);
            items.push(json!({
                "shape": shape, "x": 40 + column * 165, "y": 50 + row * 150, "width": 110, "height": 90,
                "color": colors[index % colors.len()], "fill": colors[(index + 3) % colors.len()],
                "thickness": 2 + index, "text": shape
            }));
        }
        items.extend([
            json!({ "shape": "arrow", "x": 80, "y": 420, "to_x": 260, "to_y": 360, "color": "red", "thickness": 10, "text": "Thick red arrow" }),
            json!({ "shape": "double_arrow", "x": 300, "y": 420, "to_x": 430, "to_y": 380 }),
            json!({ "shape": "curved_arrow", "x": 470, "y": 430, "to_x": 640, "to_y": 370, "color": "#00AA55", "thickness": 5 }),
            json!({ "shape": "line", "x": 680, "y": 420, "to_x": 830, "to_y": 370, "dashed": true, "color": "navy", "thickness": 4 }),
            json!({ "shape": "curve", "points": "860,420 900,360 940,430 980,360 1020,430 1060,370", "color": "purple", "thickness": 6 }),
            json!({ "shape": "arrow", "x": 1160, "y": 330, "to_x": 1100, "to_y": 440, "text": "Default" }),
            json!({ "shape": "path", "path": "M0 60 C0 20 40 0 60 30 C80 0 120 20 120 60 C120 100 60 130 60 130 C60 130 0 100 0 60 Z M30 55 L60 85 L95 45", "x": 40, "y": 500, "width": 130, "height": 130, "color": "crimson", "fill": "pink", "thickness": 4 }),
            json!({ "shape": "text", "text": "A plain note", "x": 230, "y": 520 }),
            json!({ "shape": "text", "text": "Red words", "color": "red", "text_size": 30, "x": 230, "y": 570 }),
            json!({ "shape": "text", "text": "Bare yellow", "color": "yellow", "background": "none", "text_size": 44, "x": 230, "y": 630 }),
            json!({ "shape": "text", "text": "On green,\nin two lines", "background": "green", "text_size": 22, "x": 480, "y": 520 }),
            json!({ "shape": "line", "x": 520, "y": 660, "to_x": 760, "to_y": 660, "color": "yellow", "opacity": 0.5, "thickness": 26 }),
            json!({ "shape": "polygon", "points": "800,520 900,500 960,580 880,640 790,600", "fill": "light blue", "fill_opacity": 0.8, "color": "none" }),
            json!({ "shape": "polyline", "points": "1000,640 1030,520 1060,640 1090,520 1120,640", "color": "teal", "thickness": 8 }),
        ]);
        let mut items: Vec<Item> = items.into_iter().map(|item| whole(read(item))).collect();
        let mut halfway = read(
            json!({ "shape": "circle", "x": 980, "y": 660, "width": 160, "height": 70, "color": "red", "thickness": 5 }),
        );
        Arc::make_mut(&mut halfway).id = 99;
        items.push(Item {
            progress: 0.6,
            ..whole(halfway)
        });
        for (name, background) in [("light", [250, 250, 252, 255]), ("dark", [30, 30, 36, 255])] {
            picture(&items, background)
                .save(out.join(format!("drawings-{name}.png")))
                .expect("the picture is saved");
        }
    }
}
