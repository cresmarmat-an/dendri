/*!
    A window that grows out of a button like a sticky bubble and goes back into
    it. The system's window is made big enough for the whole way from the start
    and never resized, because resizing a see-through window shows a blank
    frame; only what is drawn in it grows. Clicks pass through the clear rest.
*/

use egui::{Pos2, Rect, Ui, Vec2};

use crate::click_through;
use crate::emerge::vinyl;
use crate::goo::{share_in, smooth, Blob, Goo, Skin};
use crate::look::{color, Look};
use crate::paint;

/// How much faster a window goes back than it comes out.
const CLOSING_PACE: f32 = 1.4;
/** When the edges of the window travel: the ones that face where it goes lead,
the ones that face where it came from hang back, so it stretches on the way.
All of these are shares of the whole animation. */
const LEADING: std::ops::Range<f32> = 0.0..0.62;
const GROWING: std::ops::Range<f32> = 0.16..0.78;
const TRAILING: std::ops::Range<f32> = 0.3..0.94;
/// When its corners go from round to the window's own, before anything is in it.
const SQUARING: std::ops::Range<f32> = 0.35..0.72;
/// When it turns from Dendri's violet into the window's colors.
const RIPENING: std::ops::Range<f32> = 0.08..0.5;
/// When the strand to where it came from thins, and how long the rest takes to slip back.
const THINNING: std::ops::Range<f32> = 0.3..0.72;
const LETTING_GO: f32 = 0.16;
/// When what is in the window fades in.
const FILLING: std::ops::Range<f32> = 0.72..1.0;
/// The largest round end a strand holds on to, in points.
const GRIP: f32 = 110.0;
/// How much smaller the drop is at the start than the button it comes from.
const BUD: f32 = 0.9;

/// Where a window comes out of, in screen points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    Button(Rect),
    /// Dendri itself, when no button is on the screen: the middle of its body and half its width.
    Dendri(Pos2, f32),
}

impl Origin {
    fn center(&self) -> Pos2 {
        match self {
            Self::Button(rect) => rect.center(),
            Self::Dendri(center, _) => *center,
        }
    }

    fn radius(&self) -> f32 {
        match self {
            Self::Button(rect) => rect.height() / 2.0,
            Self::Dendri(_, girth) => *girth,
        }
    }
}

/// The system's window and the part of it that shows once it is open, in screen points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub window: Rect,
    pub panel: Rect,
}

impl Frame {
    /// Room for `panel` and the way to `origin` and to `dendri`, which it may go back into.
    fn around(panel: Rect, origin: Origin, dendri: Rect) -> Self {
        let from = Rect::from_center_size(origin.center(), Vec2::splat(origin.radius() * 2.0));
        // Whole points, so nothing in the window sits between pixels.
        let whole = panel.union(from).union(dendri);
        Self {
            window: Rect::from_min_max(whole.min.floor(), whole.max.ceil()),
            panel,
        }
    }

    /// The panel inside the window.
    pub fn inner(&self) -> Rect {
        self.panel.translate(-self.window.min.to_vec2())
    }
}

/// How far a window has unfolded, and out of what.
#[derive(Debug, Default)]
pub struct Unfolding {
    /// 0 is inside its button, 1 is open.
    at: f32,
    frame: Option<Frame>,
    origin: Option<Origin>,
    was_open: bool,
}

impl Unfolding {
    /** Moves on by one frame and says where the window belongs, or nothing once
    it is gone. `panel` is where it opens and `dendri` is Dendri's window. */
    pub fn step(
        &mut self,
        ctx: &egui::Context,
        look: &Look,
        open: bool,
        panel: Rect,
        origin: Origin,
        dendri: Rect,
    ) -> Option<Frame> {
        if open && self.frame.is_none() {
            // Without the system's cursor, clear parts would swallow clicks, so there are none.
            let reaches = click_through::works() && !look.reduce_motion;
            self.frame = Some(if reaches {
                Frame::around(panel, origin, dendri)
            } else {
                Frame {
                    window: panel,
                    panel,
                }
            });
            self.at = if reaches { 0.0 } else { 1.0 };
        }
        if open != self.was_open {
            // It goes back to where the button is now, not where it was.
            self.origin = Some(origin);
            self.was_open = open;
        }
        let frame = self.frame?;
        self.at = if frame.window == frame.panel {
            f32::from(u8::from(open))
        } else {
            let pace = if open { 1.0 } else { -CLOSING_PACE };
            look.travel(ctx, self.at, pace, look.theme.motion.bubble)
        };
        if !open && self.at <= 0.0 {
            self.frame = None;
        }
        self.frame
    }

    /// The window is on its way, out of its button or back into it.
    pub fn is_moving(&self) -> bool {
        self.frame.is_some() && self.at > 0.0 && self.at < 1.0
    }

    /// Whether any of the window is on the screen.
    pub fn is_shown(&self) -> bool {
        self.frame.is_some()
    }

    /// Whether what is in the window has begun to show.
    pub fn is_filled(&self) -> bool {
        self.at > FILLING.start
    }

    /** Draws the bubble over what is in the window, fading away, so its content
    shows up as one picture. Fading the content itself would let the shadow of
    each card show through the card. */
    pub fn cover(&self, ui: &Ui, look: &Look, bubble: &Bubble) {
        let left = 1.0 - smooth(share_in(self.at, FILLING));
        if left <= 0.0 {
            return;
        }
        let mut goo = Goo::new(paint::pixel(ui.painter()), None);
        goo.pill(bubble.rect, bubble.corner, own_skin(look).faded(left));
        ui.painter().add(goo.into_shape());
    }

    /** Draws the bubble the window is at the moment and returns it. `panel`
    is where the window opens, inside the system's window, whose top left is
    at `window` on the screen. */
    pub fn paint(&self, ui: &Ui, look: &Look, panel: Rect, window: Pos2) -> Bubble {
        let (Some(origin), true) = (self.origin, self.at < 1.0) else {
            return Bubble {
                rect: panel,
                corner: look.theme.radius.window,
            };
        };
        // A window the user moved away may not reach its button anymore; it goes as near as it can.
        let radius = origin.radius();
        let room = ui.max_rect().shrink(radius);
        let root = room.clamp(origin.center() - window.to_vec2());
        let shape = grown(self.at, root, radius * BUD, panel, look.theme.radius.window);
        let vinyl = vinyl(look);
        let skin = vinyl.toward(own_skin(look), smooth(share_in(self.at, RIPENING)));
        let mut goo = Goo::new(paint::pixel(ui.painter()), None);
        goo.pill(shape.rect, shape.corner, skin);
        // At least as round as the corners, or it would stick out of them.
        let grip = (shape.rect.size().min_elem() / 2.0)
            .min(GRIP)
            .max(shape.corner);
        let end = Blob {
            center: shape.rect.shrink(grip).clamp(root),
            radius: grip,
            skin,
        };
        let start = Blob {
            center: root,
            radius: radius * BUD,
            skin: vinyl,
        };
        let hold = 1.0 - smooth(share_in(self.at, THINNING));
        goo.strand(&start, &end, hold);
        if hold <= 0.0 {
            let back = share_in(self.at, THINNING.end..THINNING.end + LETTING_GO);
            goo.let_go(&start, &end, back);
        } else {
            // The drop still in the button or in Dendri, which lie in front of this window.
            goo.blob(&start);
        }
        ui.painter().add(goo.into_shape());
        shape
    }
}

/// The rounded box a window is at the moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bubble {
    pub rect: Rect,
    corner: f32,
}

/// The window's own colors, before anything is in it.
fn own_skin(look: &Look) -> Skin {
    let palette = &look.theme.palette;
    Skin {
        top: color(palette.sky_top),
        bottom: color(palette.sky_bottom),
    }
}

/// The box between a drop of `radius` at `root` and `panel`, `at` this moment.
fn grown(at: f32, root: Pos2, radius: f32, panel: Rect, corner: f32) -> Bubble {
    let drop = Rect::from_center_size(root, Vec2::splat(radius * 2.0));
    let ease = |range| egui::emath::easing::cubic_in_out(share_in(at, range));
    let (lead, grow, trail) = (ease(LEADING), ease(GROWING), ease(TRAILING));
    let mix = |from: f32, to: f32, share: f32| from + (to - from) * share;
    let goes_left = panel.center().x < root.x;
    let (left, right) = if goes_left {
        (lead, trail)
    } else {
        (trail, lead)
    };
    let rect = Rect::from_min_max(
        Pos2::new(
            mix(drop.left(), panel.left(), left),
            mix(drop.top(), panel.top(), grow),
        ),
        Pos2::new(
            mix(drop.right(), panel.right(), right),
            mix(drop.bottom(), panel.bottom(), grow),
        ),
    );
    let round = rect.size().min_elem() / 2.0;
    Bubble {
        rect,
        corner: mix(round, corner.min(round), smooth(share_in(at, SQUARING))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Rect = Rect {
        min: Pos2::new(520.0, 240.0),
        max: Pos2::new(1400.0, 840.0),
    };
    const BUTTON: Pos2 = Pos2::new(1785.0, 683.0);

    #[test]
    fn it_starts_as_a_drop_in_its_button_and_ends_as_the_window() {
        let start = grown(0.0, BUTTON, 16.0, PANEL, 22.0);
        assert_eq!(start.rect.center(), BUTTON);
        assert_eq!((start.rect.width(), start.corner), (32.0, 16.0));
        let end = grown(1.0, BUTTON, 16.0, PANEL, 22.0);
        assert_eq!((end.rect, end.corner), (PANEL, 22.0));
    }

    #[test]
    fn it_stretches_toward_where_it_opens_before_it_lets_go() {
        for root in [BUTTON, Pos2::new(130.0, 300.0)] {
            let middle = grown(0.3, root, 16.0, PANEL, 22.0).rect;
            let (front, back) = if root.x > PANEL.center().x {
                (root.x - middle.left(), root.x - middle.right())
            } else {
                (middle.right() - root.x, middle.left() - root.x)
            };
            assert!(front > 100.0, "the front edge is on its way: {front}");
            assert!(back < 40.0, "the back edge still hangs on: {back}");
        }
    }

    #[test]
    fn the_window_has_room_for_the_whole_way() {
        let dendri = Rect::from_min_size(Pos2::new(1804.0, 615.0), Vec2::splat(109.0));
        let button = Rect::from_center_size(BUTTON, Vec2::splat(36.0));
        let frame = Frame::around(PANEL, Origin::Button(button), dendri);
        for step in 0..=20 {
            let shape = grown(step as f32 / 20.0, BUTTON, 16.0, PANEL, 22.0).rect;
            assert!(frame.window.contains_rect(shape), "{shape:?}");
        }
        assert!(frame.window.contains_rect(dendri) && frame.window.contains_rect(button));
        assert_eq!(frame.inner().size(), PANEL.size());
    }
}
