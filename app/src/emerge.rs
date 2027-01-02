/*!
    The prompt bar's buttons bubbling out of Dendri and back into it. The row is
    always laid out where it rests, so typing and clicking never wait for this;
    only what is painted moves. Each part of the row leaves Dendri as a drop in
    its violet, joined to its neighbors by strands that thin and let go, and
    takes its own look on the way. The farthest leaves first. Closing plays the
    same moments backward, so turning around halfway never jumps.
*/

use egui::emath::TSTransform;
use egui::epaint::shape_transform::adjust_colors;
use egui::layers::ShapeIdx;
use egui::{Pos2, Rect, Shape, Ui, Vec2};

use crate::edge_mask::next_shape;
use crate::goo::{share_in, smooth, Blob, Goo, Skin, INSIDE};
use crate::look::{color, Look};
use crate::paint;

/// How much faster the buttons go back into Dendri than they come out.
const CLOSING_PACE: f32 = 1.5;
/// How much later each part leaves than the one farther out, and the most this adds up to.
const DEPARTURE_GAP: f32 = 0.08;
const DEPARTURES: f32 = 0.24;
/// How long each part travels. All of these are shares of the whole animation.
const TRAVEL: f32 = 0.5;
/// How much a part has to push before it is off; at 1 it leaves at full speed.
const PUSH: f32 = 1.35;
/// How long after leaving a part's strand begins to thin, and when it lets go.
const THINNING: std::ops::Range<f32> = 0.18..0.56;
/// How long a strand that let go takes to slip back into what it joined.
const LETTING_GO: f32 = 0.12;
/// When after leaving a part turns from Dendri's violet into its own look.
const RIPENING: std::ops::Range<f32> = 0.22..0.5;
/// When a part wider than a button stretches to its full width.
const STRETCHING: std::ops::Range<f32> = 0.2..0.58;
/// When what is written in such a part fades in.
const WRITING: std::ops::Range<f32> = 0.52..0.76;
/// When the feed fades in, counted from the start.
const FEED: std::ops::Range<f32> = 0.6..0.88;
/// How big a drop is as it leaves Dendri, as a part of its full size.
const BUD: f32 = 0.45;
/// How far past its place a part swings before it settles, in points.
const SWING: f32 = 5.0;
/// How much of Dendri's light and dark shades its goo carries.
const GOO_LIGHT: f32 = 0.35;
const GOO_DARK: f32 = 0.25;

/// How far the bar has come out of Dendri.
#[derive(Debug, Default)]
pub struct Emergence {
    /// 0 is inside Dendri, 1 is at rest.
    at: f32,
}

impl Emergence {
    /// Moves on by one frame toward open or shut, and says where it is.
    pub fn step(&mut self, ctx: &egui::Context, look: &Look, open: bool) -> f32 {
        let pace = if open { 1.0 } else { -CLOSING_PACE };
        self.at = look.travel(ctx, self.at, pace, look.theme.motion.bubble);
        self.at
    }

    /// Goes all the way at once.
    pub fn jump(&mut self, open: bool) -> f32 {
        self.at = if open { 1.0 } else { 0.0 };
        self.at
    }

    /// The bar is on its way, out of Dendri or back into it.
    pub fn is_moving(&self) -> bool {
        self.at > 0.0 && self.at < 1.0
    }

    /// Nothing of the bar is out of Dendri.
    pub fn is_inside(&self) -> bool {
        self.at <= 0.0
    }
}

/// How much of the feed shows at this moment.
pub fn feed_opacity(at: f32) -> f32 {
    smooth(share_in(at, FEED))
}

/// One thing in the row and the shapes it painted.
struct Part {
    rect: Rect,
    skin: Skin,
    from: ShapeIdx,
    to: ShapeIdx,
}

/// The parts of the row, noted as they are painted.
pub struct Parts {
    /// Where the goo goes, under all of them.
    under: ShapeIdx,
    /// The size of a round button, which every part starts out as.
    round: f32,
    list: Vec<Part>,
}

impl Parts {
    /// Call before the row paints anything. `round` is the size of its buttons.
    pub fn new(ui: &Ui, round: f32) -> Self {
        Self {
            under: ui.painter().add(Shape::Noop),
            round,
            list: Vec::new(),
        }
    }

    /// Notes that everything painted since the last part, or since the start, is one part at `rect`.
    pub fn add(&mut self, ui: &Ui, rect: Rect, skin: Skin) {
        let from = self
            .list
            .last()
            .map_or(ShapeIdx(self.under.0 + 1), |part| part.to);
        self.list.push(Part {
            rect,
            skin,
            from,
            to: next_shape(ui.ctx(), ui.layer_id()),
        });
    }

    /** Moves what was painted to where it is `at` this moment, coming out of
    `dendri`: the middle of its body and half its width. */
    pub fn emerge(mut self, ui: &Ui, look: &Look, at: f32, dendri: (Pos2, f32)) {
        if at >= 1.0 {
            return;
        }
        let (body, girth) = dendri;
        let vinyl = vinyl(look);
        let mut goo = Goo::new(paint::pixel(ui.painter()), Some(dendri));
        // On the left of the screen the text field is the nearest, on the right it is the farthest.
        self.list
            .sort_by(|one, other| near(one.rect, body).total_cmp(&near(other.rect, body)));
        let mut nearer = Blob {
            center: body,
            radius: girth * INSIDE,
            skin: vinyl,
        };
        for (index, part) in self.list.iter().enumerate() {
            let moment = Moment::of(at, index, self.list.len());
            let home = round_end(part.rect, self.round, body);
            let blob = moment.blob(home, body, vinyl, part.skin);
            // From round to its full length, away from Dendri.
            let ball = Rect::from_center_size(blob.center, Vec2::splat(blob.radius * 2.0));
            let whole = part.rect.translate(blob.center - home.center());
            let pill = ball.lerp_towards(&whole, moment.stretch);
            goo.pill(pill, blob.radius, blob.skin);
            goo.strand(&nearer, &blob, moment.hold);
            if moment.hold <= 0.0 {
                goo.let_go(&nearer, &blob, moment.slipped);
            }
            self.carry(ui, part, &moment, home, &blob);
            // The next part hangs on this one's far end.
            nearer = blob;
            nearer.center.x += 2.0 * (pill.center().x - blob.center.x);
        }
        ui.painter().set(self.under, goo.into_shape());
    }

    /// Puts a part's own shapes on its blob and fades them in as it takes its look.
    fn carry(&self, ui: &Ui, part: &Part, moment: &Moment, home: Rect, blob: &Blob) {
        let scale = blob.radius * 2.0 / home.height();
        let place = TSTransform::new(
            blob.center.to_vec2() - home.center().to_vec2() * scale,
            scale,
        );
        let wide = part.rect.width() > home.width() + 1.0;
        // A long part would show its far end early, so it waits until it is stretched.
        let opacity = if wide { moment.written } else { moment.ripe };
        ui.ctx().graphics_mut(|graphics| {
            let list = graphics.entry(ui.layer_id());
            list.transform_range(part.from, part.to, place);
            for index in part.from.0..part.to.0 {
                list.mutate_shape(ShapeIdx(index), |clipped| {
                    adjust_colors(&mut clipped.shape, move |color| {
                        *color = color.gamma_multiply(opacity);
                    });
                });
            }
        });
    }
}

/// Where one part is in its own journey, each from 0 to 1.
struct Moment {
    travel: f32,
    swing: f32,
    size: f32,
    ripe: f32,
    stretch: f32,
    written: f32,
    hold: f32,
    slipped: f32,
}

impl Moment {
    /// `index` counts from the part nearest to Dendri, which leaves last.
    fn of(at: f32, index: usize, count: usize) -> Self {
        let waiting = count.saturating_sub(1) as f32;
        let gap = DEPARTURE_GAP.min(DEPARTURES / waiting.max(1.0));
        let since = at - gap * (count - 1 - index) as f32;
        let going = egui::emath::easing::cubic_out(share_in(since, 0.0..TRAVEL).powf(PUSH));
        let thinned = share_in(since, THINNING);
        Self {
            travel: going,
            swing: (std::f32::consts::PI * share_in(since, TRAVEL * 0.6..TRAVEL * 1.4)).sin(),
            size: BUD + (1.0 - BUD) * going,
            ripe: smooth(share_in(since, RIPENING)),
            stretch: egui::emath::easing::cubic_in_out(share_in(since, STRETCHING)),
            written: smooth(share_in(since, WRITING)),
            hold: 1.0 - smooth(thinned),
            slipped: share_in(since, THINNING.end..THINNING.end + LETTING_GO),
        }
    }

    fn blob(&self, home: Rect, body: Pos2, vinyl: Skin, own: Skin) -> Blob {
        let away = (home.center() - body).normalized();
        Blob {
            center: body.lerp(home.center(), self.travel) + away * SWING * self.swing,
            radius: home.height() / 2.0 * self.size,
            skin: vinyl.toward(own, self.ripe),
        }
    }
}

/// How far the nearest edge of `rect` is from Dendri, sideways.
fn near(rect: Rect, body: Pos2) -> f32 {
    (rect.left() - body.x).max(body.x - rect.right())
}

/** The square around the end of `rect` nearest to Dendri, as big as a button.
A part taller than one line is as round there as a button is. */
fn round_end(rect: Rect, round: f32, body: Pos2) -> Rect {
    let half = Vec2::splat(round / 2.0).min(rect.size() / 2.0);
    let inner = rect.shrink2(half);
    Rect::from_center_size(inner.clamp(body), half * 2.0)
}

/// The violet of Dendri's side, lit from above like its body.
pub fn vinyl(look: &Look) -> Skin {
    let mascot = &look.theme.mascot;
    Skin {
        top: color(mascot.body.mix(mascot.body_light, GOO_LIGHT)),
        bottom: color(mascot.body.mix(mascot.body_dark, GOO_DARK)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any number of buttons a row may have, the text field included.
    const COUNTS: std::ops::RangeInclusive<usize> = 1..=8;

    #[test]
    fn the_farthest_leaves_first() {
        let early = [0, 3].map(|index| Moment::of(0.15, index, 4).travel);
        assert!(early[1] > early[0], "{early:?}");
        assert_eq!(Moment::of(0.0, 3, 4).travel, 0.0);
    }

    #[test]
    fn every_part_is_at_rest_and_itself_at_the_end() {
        for count in COUNTS {
            for index in 0..count {
                let end = Moment::of(1.0, index, count);
                for (what, value, wanted) in [
                    ("travel", end.travel, 1.0),
                    ("size", end.size, 1.0),
                    ("ripe", end.ripe, 1.0),
                    ("stretch", end.stretch, 1.0),
                    ("written", end.written, 1.0),
                    ("swing", end.swing, 0.0),
                    ("hold", end.hold, 0.0),
                    ("slipped", end.slipped, 1.0),
                ] {
                    assert!(
                        (value - wanted).abs() < 1e-3,
                        "{what} of part {index} of {count} ends at {value}"
                    );
                }
            }
        }
        assert_eq!(feed_opacity(1.0), 1.0);
    }

    #[test]
    fn a_part_starts_from_its_end_nearest_to_dendri() {
        let field = Rect::from_min_size(Pos2::new(100.0, 40.0), Vec2::new(400.0, 36.0));
        let right = round_end(field, 36.0, Pos2::new(900.0, 58.0));
        assert_eq!((right.right(), right.size()), (500.0, Vec2::splat(36.0)));
        let left = round_end(field, 36.0, Pos2::new(20.0, 58.0));
        assert_eq!(left.left(), 100.0);
        // A long request makes the field taller; its bubble stays level with the buttons.
        let tall = Rect::from_min_size(field.min, Vec2::new(400.0, 200.0));
        assert_eq!(round_end(tall, 36.0, Pos2::new(900.0, 58.0)), right);
    }
}
