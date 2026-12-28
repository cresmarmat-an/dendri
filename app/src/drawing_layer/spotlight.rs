/*!
    Darkens a display except for what stands in a spotlight. The darkness is
    one small picture stretched over the display, with soft edges around every
    spot, made again only when a spotlight comes, changes or goes.
*/

use std::sync::Arc;

use dendri_agent::drawing::{Drawing, Figure};
use egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};

use super::canvas::{Canvas, Item};
use super::inside::holds;

/// Points of the display each pixel of the darkness covers; its soft edges hide how coarse it is.
const CELL: f32 = 4.0;
/// Width of the soft edge around a spot, in points.
const SOFT_EDGE: f32 = 14.0;

/// The darkness on one display and the spotlights it was made for.
pub(super) struct Darkness {
    spots: Vec<Arc<Drawing>>,
    size: Vec2,
    texture: TextureHandle,
}

impl Darkness {
    fn is_for(&self, spots: &[Arc<Drawing>], size: Vec2) -> bool {
        self.size == size
            && self.spots.len() == spots.len()
            && self
                .spots
                .iter()
                .zip(spots)
                .all(|(made_for, now)| Arc::ptr_eq(made_for, now))
    }
}

impl Canvas<'_> {
    /// Paints the darkness under everything else, as far in as its strongest spotlight is.
    pub(super) fn darken(&self, items: &[Item], kept: &mut Option<Darkness>) {
        let lit: Vec<&Item> = items
            .iter()
            .filter(|item| item.drawing.style.dim.is_some() && item.progress > 0.0)
            .collect();
        let strength = lit
            .iter()
            .filter_map(|item| {
                let dim = item.drawing.style.dim?;
                Some(dim * item.progress * item.opacity * item.drawing.style.opacity)
            })
            .fold(0.0_f32, f32::max);
        if strength <= 0.0 {
            *kept = None;
            return;
        }
        let screen = self.painter.clip_rect();
        let spots: Vec<Arc<Drawing>> = lit.iter().map(|item| Arc::clone(&item.drawing)).collect();
        if kept
            .as_ref()
            .is_none_or(|kept| !kept.is_for(&spots, screen.size()))
        {
            let outlines: Vec<Vec<Pos2>> =
                spots.iter().flat_map(|spot| self.outlines(spot)).collect();
            let texture = self.painter.ctx().load_texture(
                "drawing-darkness",
                darkness(screen.size(), &outlines),
                TextureOptions::LINEAR,
            );
            *kept = Some(Darkness {
                spots,
                size: screen.size(),
                texture,
            });
        }
        if let Some(kept) = kept {
            self.painter.image(
                kept.texture.id(),
                screen,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE.gamma_multiply(strength),
            );
        }
    }

    fn outlines(&self, drawing: &Drawing) -> Vec<Vec<Pos2>> {
        let Figure::Lines(lines) = &drawing.figure else {
            return Vec::new();
        };
        lines
            .iter()
            .filter(|line| line.closed)
            .map(|line| line.points.iter().map(|spot| self.spot(*spot)).collect())
            .collect()
    }
}

/// Black everywhere but inside the outlines, with a soft step at their edges.
fn darkness(size: Vec2, outlines: &[Vec<Pos2>]) -> ColorImage {
    let across = ((size.x / CELL).ceil() as usize).max(1);
    let down = ((size.y / CELL).ceil() as usize).max(1);
    let cell = Vec2::new(size.x / across as f32, size.y / down as f32);
    let mut dark = vec![1.0_f32; across * down];
    for outline in outlines {
        let near = Rect::from_points(outline).expand(SOFT_EDGE);
        let first = |start: f32, side: f32| (start / side).floor().max(0.0) as usize;
        let columns = first(near.left(), cell.x)..(first(near.right(), cell.x) + 1).min(across);
        let rows = first(near.top(), cell.y)..(first(near.bottom(), cell.y) + 1).min(down);
        for row in rows {
            for column in columns.clone() {
                let middle = Pos2::new((column as f32 + 0.5) * cell.x, (row as f32 + 0.5) * cell.y);
                let edge = distance_to(outline, middle);
                // Fully bright up to the outline; the soft edge lies outside it.
                let outside = if holds(outline, middle) { 0.0 } else { edge };
                let share = (outside / SOFT_EDGE).clamp(0.0, 1.0);
                let soft = share * share * (3.0 - 2.0 * share);
                let dark = &mut dark[row * across + column];
                *dark = dark.min(soft);
            }
        }
    }
    let pixels = dark
        .into_iter()
        .map(|dark| Color32::from_black_alpha((dark * f32::from(u8::MAX)).round() as u8))
        .collect();
    ColorImage::new([across, down], pixels)
}

/// How far `point` is from the nearest part of an outline.
fn distance_to(outline: &[Pos2], point: Pos2) -> f32 {
    let next = outline.iter().cycle().skip(1);
    outline
        .iter()
        .zip(next)
        .map(|(from, to)| {
            let along = *to - *from;
            let share =
                ((point - *from).dot(along) / along.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
            point.distance(*from + along * share)
        })
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_in_a_spotlight_stays_bright() {
        let square = |x: f32| {
            [
                (x, 100.0),
                (x + 100.0, 100.0),
                (x + 100.0, 200.0),
                (x, 200.0),
            ]
            .map(|(x, y)| Pos2::new(x, y))
            .to_vec()
        };
        // Two that overlap, so what one leaves dark the other still lights.
        let picture = darkness(Vec2::new(400.0, 300.0), &[square(100.0), square(150.0)]);
        let at = |x: usize, y: usize| picture.pixels()[y / 4 * picture.resolution()[0] + x / 4].a();
        assert_eq!((at(120, 150), at(170, 150), at(240, 150)), (0, 0, 0));
        assert_eq!((at(20, 150), at(120, 40), at(390, 290)), (255, 255, 255));
        let edge = at(256, 150);
        assert!(edge > 0 && edge < 255, "the edge is soft: {edge}");
    }

    #[test]
    fn a_spotlight_partly_off_the_display_is_no_trouble() {
        let outline = [(-50.0, -50.0), (900.0, -50.0), (900.0, 20.0), (-50.0, 20.0)]
            .map(|(x, y)| Pos2::new(x, y));
        let picture = darkness(Vec2::new(400.0, 300.0), &[outline.to_vec()]);
        assert_eq!(picture.pixels()[0].a(), 0);
        assert_eq!(picture.pixels().last().map(|pixel| pixel.a()), Some(255));
    }
}
