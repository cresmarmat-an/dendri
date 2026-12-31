/*!
    Sticky bubbles: round blobs that stretch a strand of themselves between
    each other as they part, thin it out and let go. This module only builds
    the shapes for one moment; `emerge` and `unfold` decide the moments.
*/

use std::f32::consts::{FRAC_PI_2, PI};

use egui::epaint::{CubicBezierShape, Mesh, Shape};
use egui::{Color32, Pos2, Rect, Stroke, Vec2};

use crate::paint;

/// How far a strand reaches around the blobs it joins, as a share of the widest it could.
const SPREAD: f32 = 0.62;
/// How far apart, in both radii together, blobs are when their strand starts to run thin.
const LOOSE: f32 = 1.4;
/// How strongly a strand's sides are drawn in toward its middle.
const PULL: f32 = 2.4;
/// The most of its own height a strand's side may be drawn in, so the two sides never cross.
const DEEPEST: f32 = 0.86;
/// Points along each side of a strand.
const STRAND_STEPS: usize = 18;
/// Rings inside a blob, so it can fade out across its width near Dendri.
const BLOB_RINGS: usize = 5;
/// The size of the drop at the end of a strand that has just let go, as a part of its blob.
const DROP: f32 = 0.16;
/// Where Dendri starts to hide what is behind it, and where it hides nothing, in body radii.
const VEIL: std::ops::Range<f32> = INSIDE..1.04;
/// How deep in Dendri a strand is rooted, in body radii: nothing shows there yet.
pub const INSIDE: f32 = 0.82;

/// A surface's color at its top and bottom edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skin {
    pub top: Color32,
    pub bottom: Color32,
}

impl Skin {
    /// This skin turned `share` of the way into `other`.
    pub fn toward(self, other: Self, share: f32) -> Self {
        Self {
            top: self.top.lerp_to_gamma(other.top, share),
            bottom: self.bottom.lerp_to_gamma(other.bottom, share),
        }
    }

    /// This skin with only `share` of its strength.
    pub fn faded(self, share: f32) -> Self {
        Self {
            top: self.top.gamma_multiply(share),
            bottom: self.bottom.gamma_multiply(share),
        }
    }

    fn at(self, down: f32) -> Color32 {
        self.top.lerp_to_gamma(self.bottom, down.clamp(0.0, 1.0))
    }
}

/// One round bubble.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    pub center: Pos2,
    pub radius: f32,
    pub skin: Skin,
}

impl Blob {
    fn mixed(&self, other: &Self, share: f32) -> Self {
        Self {
            center: self.center.lerp(other.center, share),
            radius: self.radius + (other.radius - self.radius) * share,
            skin: self.skin.toward(other.skin, share),
        }
    }

    /// The color of this blob's gradient at the height of `position`.
    fn color(&self, position: Pos2) -> Color32 {
        let down = (position.y - self.center.y) / (2.0 * self.radius.max(f32::EPSILON)) + 0.5;
        self.skin.at(down)
    }
}

/// Collects the bubbles of one moment into one mesh.
pub struct Goo {
    mesh: Mesh,
    feather: f32,
    /** Dendri's body, if the bubbles come out of it. They fade away behind its
    edge, so they seem to come from inside whichever window lies on top. */
    behind: Option<(Pos2, f32)>,
}

impl Goo {
    /// `feather` is the width of the smooth edge, one physical pixel in points.
    pub fn new(feather: f32, behind: Option<(Pos2, f32)>) -> Self {
        Self {
            mesh: Mesh::default(),
            feather,
            behind,
        }
    }

    pub fn into_shape(self) -> Shape {
        Shape::mesh(self.mesh)
    }

    pub fn blob(&mut self, blob: &Blob) {
        if blob.radius <= 0.0 {
            return;
        }
        let outline = paint::circle_points(blob.center, blob.radius);
        self.fill(blob.center, &outline, |position| blob.color(position));
    }

    /// A rounded box, such as a text field on its way to full length.
    pub fn pill(&mut self, rect: Rect, corner: f32, skin: Skin) {
        let outline = paint::rounded_rect_points(rect, corner);
        let height = rect.height().max(f32::EPSILON);
        self.fill(rect.center(), &outline, |position| {
            skin.at((position.y - rect.top()) / height)
        });
    }

    fn fill(&mut self, center: Pos2, outline: &[Pos2], color: impl Fn(Pos2) -> Color32) {
        let behind = self.behind;
        paint::fill_polygon(
            &mut self.mesh,
            center,
            outline,
            BLOB_RINGS,
            self.feather,
            |position| veiled(behind, position, color(position)),
        );
    }

    /** The strand between two blobs. `hold` is 1 while they stick together and
    falls to 0 as it thins; it also thins as they move apart. */
    pub fn strand(&mut self, from: &Blob, to: &Blob, hold: f32) {
        let Some([left, right]) = strand_sides(from, to, hold) else {
            return;
        };
        let color = |step: usize, position: Pos2| {
            let share = step as f32 / STRAND_STEPS as f32;
            veiled(self.behind, position, from.mixed(to, share).color(position))
        };
        let base = self.mesh.vertices.len() as u32;
        for step in 0..=STRAND_STEPS {
            let (a, b) = (left[step], right[step]);
            let out = (a - b).normalized() * self.feather;
            self.mesh.colored_vertex(a + out, Color32::TRANSPARENT);
            self.mesh.colored_vertex(a, color(step, a));
            self.mesh.colored_vertex(b, color(step, b));
            self.mesh.colored_vertex(b - out, Color32::TRANSPARENT);
        }
        for step in 0..STRAND_STEPS as u32 {
            for lane in 0..3 {
                let here = base + step * 4 + lane;
                self.mesh.add_triangle(here, here + 1, here + 5);
                self.mesh.add_triangle(here, here + 5, here + 4);
            }
        }
    }

    /** What is left of a strand on both blobs once it has let go: a drop on
    each that slips back in as `back` goes from 0 to 1. */
    pub fn let_go(&mut self, one: &Blob, other: &Blob, back: f32) {
        let gap = one.center.distance(other.center) - one.radius - other.radius;
        if gap <= 0.0 || back >= 1.0 {
            return;
        }
        for (blob, away) in [(one, other), (other, one)] {
            let left = 1.0 - back;
            let drop = blob.radius * DROP * left;
            let direction = (away.center - blob.center).normalized();
            let reach = blob.radius + (gap / 2.0 - drop).max(0.0) * left;
            let drop = Blob {
                center: blob.center + direction * reach,
                radius: drop,
                skin: blob.skin,
            };
            self.strand(blob, &drop, left);
            self.blob(&drop);
        }
    }
}

/// `color` faded out where `position` is behind Dendri's body.
fn veiled(behind: Option<(Pos2, f32)>, position: Pos2, color: Color32) -> Color32 {
    let Some((center, radius)) = behind else {
        return color;
    };
    let out = position.distance(center) / radius.max(f32::EPSILON);
    color.gamma_multiply(smooth(share_in(out, VEIL)))
}

/// How far `value` is through `range`, from 0 to 1.
pub fn share_in(value: f32, range: std::ops::Range<f32>) -> f32 {
    ((value - range.start) / (range.end - range.start)).clamp(0.0, 1.0)
}

/// Smoothstep: a slow start and a soft landing.
pub fn smooth(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}

/** The two sides of the strand between two blobs, from the first to the
second, or nothing when one blob is inside the other or it holds nothing.
Each side leaves its blob along the blob's own curve, so the join is smooth. */
fn strand_sides(from: &Blob, to: &Blob, hold: f32) -> Option<[Vec<Pos2>; 2]> {
    let between = to.center - from.center;
    let distance = between.length();
    let (first, second) = (from.radius, to.radius);
    let empty = hold <= 0.0 || first <= 0.0 || second <= 0.0;
    if empty || distance <= (first - second).abs() {
        return None;
    }
    let angle = |cosine: f32| cosine.clamp(-1.0, 1.0).acos();
    // Where the circles cross, measured from the line between them; 0 when they are apart.
    let (cross_first, cross_second) = if distance < first + second {
        let (a, b, d) = (first * first, second * second, distance * distance);
        (
            angle((a + d - b) / (2.0 * first * distance)),
            angle((b + d - a) / (2.0 * second * distance)),
        )
    } else {
        (0.0, 0.0)
    };
    // The widest a strand could wrap: the line that touches both circles.
    let widest = angle((first - second) / distance);
    let stretched = (LOOSE * (first + second) / distance).min(1.0);
    let spread = SPREAD * hold.min(1.0) * stretched;
    let leaves = cross_first + (widest - cross_first) * spread;
    let lands = PI - cross_second - (PI - cross_second - widest) * spread;
    let heading = between.angle();
    let side = |sign: f32| {
        let toward_angle = |angle: f32| Vec2::angled(heading + sign * angle);
        let start = from.center + toward_angle(leaves) * first;
        let end = to.center + toward_angle(lands) * second;
        let reach = first + second;
        let handle =
            (spread * PULL).min(start.distance(end) / reach) * (distance * 2.0 / reach).min(1.0);
        // A handle this long, in radii, would put the side's own curve on the middle line.
        let limit = |angle: f32| {
            if angle < FRAC_PI_2 {
                angle.tan() * DEEPEST
            } else {
                f32::INFINITY
            }
        };
        let (leaving, landing) = (handle.min(limit(leaves)), handle.min(limit(PI - lands)));
        let curve = CubicBezierShape::from_points_stroke(
            [
                start,
                start + toward_angle(leaves - FRAC_PI_2) * first * leaving,
                end + toward_angle(lands + FRAC_PI_2) * second * landing,
                end,
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
        (0..=STRAND_STEPS)
            .map(|step| curve.sample(step as f32 / STRAND_STEPS as f32))
            .collect::<Vec<Pos2>>()
    };
    Some([side(1.0), side(-1.0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(x: f32, radius: f32) -> Blob {
        Blob {
            center: Pos2::new(x, 50.0),
            radius,
            skin: Skin {
                top: Color32::WHITE,
                bottom: Color32::BLACK,
            },
        }
    }

    /// The strand's thickness halfway.
    fn waist(from: &Blob, to: &Blob, hold: f32) -> f32 {
        strand_sides(from, to, hold).map_or(0.0, |[a, b]| {
            a[STRAND_STEPS / 2].distance(b[STRAND_STEPS / 2])
        })
    }

    #[test]
    fn a_strand_thins_as_it_stretches_and_as_it_lets_go() {
        let from = blob(0.0, 18.0);
        let widths = [30.0, 45.0, 60.0].map(|x| waist(&from, &blob(x, 18.0), 1.0));
        assert!(
            widths[0] > widths[1] && widths[1] > widths[2],
            "stretching: {widths:?}"
        );
        assert!(widths[2] > 0.0);
        let [a, b] = strand_sides(&from, &blob(45.0, 18.0), 1.0).expect("they are joined");
        assert!(
            waist(&from, &blob(45.0, 18.0), 1.0) < a[0].distance(b[0]),
            "a strand is drawn in at its middle"
        );
        let holds = [1.0, 0.5, 0.1].map(|hold| waist(&from, &blob(45.0, 18.0), hold));
        assert!(
            holds[0] > holds[1] && holds[1] > holds[2],
            "letting go: {holds:?}"
        );
        assert!(strand_sides(&from, &blob(45.0, 18.0), 0.0).is_none());
    }

    #[test]
    fn a_strand_starts_and_ends_on_its_blobs() {
        for (from, to) in [
            (blob(0.0, 26.0), blob(60.0, 18.0)),
            (blob(80.0, 9.0), blob(60.0, 18.0)),
        ] {
            for side in strand_sides(&from, &to, 0.8).expect("they are joined") {
                let ends = (side[0], side[STRAND_STEPS]);
                assert!((ends.0.distance(from.center) - from.radius).abs() < 1e-3);
                assert!((ends.1.distance(to.center) - to.radius).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn a_blob_inside_another_needs_no_strand() {
        assert!(strand_sides(&blob(0.0, 26.0), &blob(4.0, 10.0), 1.0).is_none());
        assert!(strand_sides(&blob(0.0, 26.0), &blob(60.0, 0.0), 1.0).is_none());
    }

    #[test]
    fn nothing_shows_over_dendris_face() {
        let behind = Some((Pos2::ZERO, 26.0));
        let clear = |x: f32| veiled(behind, Pos2::new(x, 0.0), Color32::WHITE).a();
        assert_eq!(clear(5.0), 0);
        assert_eq!(clear(28.0), 255);
        assert_eq!(veiled(None, Pos2::ZERO, Color32::WHITE), Color32::WHITE);
    }
}
