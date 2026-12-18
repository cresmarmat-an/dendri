/*!
    Everything Dendri does to the desktop: look at the screen, move the pointer,
    type, and keep its own windows out of both.

    Screenshots always go through `capture`, which first hides Dendri's windows from
    the capture (Windows 10 2004 and later) or briefly hides them on older systems,
    so the model never sees Dendri's own UI.
*/

mod capture;
mod chrome;
mod input;
pub mod launch;
#[cfg(windows)]
mod own;
mod passthrough;
mod pointer;
mod shield;
mod single_instance;
pub mod speech;

pub use capture::{capture, displays, DisplayInfo, ImageFormat, Screenshot};
pub use chrome::flatten_frameless_windows;
pub use input::{Button, Desktop, Key};
pub use passthrough::set_click_through;
pub use pointer::global_cursor;
pub use shield::{
    capture_exclusion_supported, exclude_own_windows_from_capture, own_window_at, HiddenOwnWindows,
};
pub use single_instance::{claim_single_instance, Guard as InstanceGuard, Instance};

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
}
