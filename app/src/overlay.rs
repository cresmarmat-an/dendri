/*!
    Clear windows that cover a whole display and let every click through, for
    what Dendri shows over other apps. Each is created tiny, made click-through
    and only then moved over its display, so it never catches a click or shows
    a frame on the way. One the user draws on catches clicks until they are done.
*/

use dendri_desktop::ScreenRect;
use egui::{ViewportBuilder, WindowLevel};

/// Size of the window before it is moved over its display.
const STARTING_SIZE: f32 = 1.0;
/// Physical pixels the window may differ from its display and still be drawn on.
const SIZE_SLACK: f32 = 2.0;

/// A window for `title`. Nothing shows the title; the app finds the window by it.
pub fn window(title: &str) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_has_shadow(false)
        .with_taskbar(false)
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_inner_size([STARTING_SIZE, STARTING_SIZE])
}

/** Moves the window over `area`, behind the windows titled in `in_front`, and
says whether it is there, so points land where they belong. It `catches` clicks
only when asked to. */
pub fn covers(
    ctx: &egui::Context,
    title: &str,
    area: ScreenRect,
    in_front: &[&str],
    catches: bool,
) -> bool {
    if !dendri_desktop::cover_with_layer(title, area, in_front, catches) {
        return false;
    }
    let size = ctx.viewport_rect().size() * ctx.pixels_per_point();
    (size.x - area.width as f32).abs() <= SIZE_SLACK
        && (size.y - area.height as f32).abs() <= SIZE_SLACK
}

/// Lets clicks through the window again at once, without waiting for it to be drawn.
pub fn release(title: &str) {
    dendri_desktop::set_click_through(title, true);
}
