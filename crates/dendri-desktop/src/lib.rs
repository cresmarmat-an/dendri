/*!
    Everything Dendri does to the desktop: look at the screen, move the pointer,
    type, listen, speak, and keep its own windows out of screenshots.

    Screenshots always go through `capture`, which first hides Dendri's windows from
    the capture (Windows 10 2004 and later) or briefly hides them on older systems,
    so the model never sees Dendri's own UI.
*/

mod alert;
pub mod apps;
mod capture;
pub mod change;
pub mod controls;
mod escape;
mod frameless;
mod input;
pub mod launch;
pub mod mic;
pub mod mouse_watch;
pub mod notify;
// Only Windows plays sound so far.
#[cfg(windows)]
mod own;
pub mod pacing;
pub mod pdf;
#[cfg_attr(not(windows), allow(dead_code))]
mod playback;
mod pointer;
pub mod presence;
mod process;
mod reach;
#[cfg(windows)]
mod registry;
pub mod selection;
mod shield;
mod single_instance;
pub mod speaker;
pub mod speech;
pub mod startup;
pub mod stretches;
pub mod system;
pub mod this_system;
pub mod underlay;
pub mod when;

pub use alert::show_error;
pub use capture::{capture, displays, encode, DisplayInfo, ImageFormat, Screenshot};
pub use escape::{DoublePress, EscapeWatch};
pub use frameless::{cover_with_layer, guard_frameless_windows, set_click_through};
pub use input::{Button, Desktop, Key};
pub use pointer::global_cursor;
pub use process::ProcessTree;
pub use reach::{Reach, Route, Ways, WindowAt};
pub use shield::{
    capture_exclusion_supported, exclude_own_windows_from_capture, own_window_at,
    own_window_clicked_at, own_windows_shown_in_captures, show_own_windows_in_captures,
    HiddenOwnWindows,
};
pub use single_instance::{claim_single_instance, Guard as InstanceGuard, Instance};

/// A rectangle on the screen in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

impl From<&DisplayInfo> for ScreenRect {
    fn from(display: &DisplayInfo) -> Self {
        Self {
            x: display.x,
            y: display.y,
            width: i32::try_from(display.width).unwrap_or(i32::MAX),
            height: i32::try_from(display.height).unwrap_or(i32::MAX),
        }
    }
}

/// Errors from desktop access.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    #[error("no display found{0}")]
    NoDisplay(String),
    #[error("screen capture failed: {0}")]
    Capture(String),
    #[error("could not encode the screenshot: {0}")]
    Encode(#[from] image::ImageError),
    #[error("input failed: {0}")]
    Input(String),
    #[error("could not open it: {0}")]
    Launch(String),
    #[error("could not watch the keyboard: {0}")]
    Keyboard(String),
    #[error("could not show a notification: {0}")]
    Notify(String),
    #[error("could not read the document: {0}")]
    Document(String),
}
