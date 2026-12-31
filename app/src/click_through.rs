/*!
    Lets clicks fall through the clear parts of a see-through window. The
    window gets no pointer events while they fall through, so the cursor is
    read from the system.
*/

use std::time::Duration;

use egui::{Pos2, Rect, ViewportCommand};

/// How often a window looks at the cursor while clicks pass through it.
const POLL: Duration = Duration::from_millis(60);
/// Points around each control that still count as the control for clicks.
const HIT_SLOP: f32 = 4.0;

/// Whether this system says where the cursor is, which a window that covers more than it shows needs.
pub fn works() -> bool {
    dendri_desktop::global_cursor().is_some()
}

/// Whether clicks fall through one window at the moment.
#[derive(Debug, Default)]
pub struct ClickThrough {
    on: bool,
}

impl ClickThrough {
    /// Lets clicks through the window titled `title`, except over `hits`.
    pub fn update(&mut self, ctx: &egui::Context, title: &str, hits: &[Rect]) {
        let over_content = cursor_in_window(ctx)
            .map(|cursor| hits.iter().any(|hit| hit.expand(HIT_SLOP).contains(cursor)));
        // An open menu can hang over the edge of what holds it.
        let busy = ctx.input(|input| input.pointer.any_down()) || egui::Popup::is_any_open(ctx);
        // Without a system cursor reading the window keeps every click.
        let through = over_content == Some(false) && !busy;
        /* Set only on a change: the window keeps it even when the windowing library
        restyles it. On Windows the library's own switch blanks the window, so a window
        that is not ready yet is simply tried again on the next pass. */
        if through != self.on {
            let applied = dendri_desktop::set_click_through(title, through);
            if !applied && !cfg!(windows) {
                ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(through));
            }
            if applied || !cfg!(windows) {
                self.on = through;
            }
        }
        if self.on {
            ctx.request_repaint_after(POLL);
        }
    }
}

/// Where the system cursor is inside this window, in points.
fn cursor_in_window(ctx: &egui::Context) -> Option<Pos2> {
    let (x, y) = dendri_desktop::global_cursor()?;
    let (inner, scale) = ctx.input(|input| {
        let info = input.viewport();
        (info.inner_rect, info.native_pixels_per_point)
    });
    let inner = inner?;
    let scale = scale.unwrap_or(1.0).max(0.1);
    let cursor = Pos2::new(x as f32 / scale, y as f32 / scale);
    Some(cursor - inner.min.to_vec2())
}
