/*!
    Everything Axon does to the desktop: look at the screen, move the pointer,
    type, and keep its own windows out of both.

    Screenshots always go through `capture`, which first hides Axon's windows from
    the capture (Windows 10 2004 and later) or briefly hides them on older systems,
    so the model never sees Axon's own UI.
*/

mod capture;
mod input;
mod shield;

pub use capture::{capture, displays, DisplayInfo, ImageFormat, Screenshot};
pub use input::{Button, Desktop, Key};
pub use shield::{
    capture_exclusion_supported, exclude_own_windows_from_capture, own_window_at, HiddenOwnWindows,
};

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
}
