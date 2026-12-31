/*!
    The Dendri mascot: a matte vinyl toy with stubby arms and feet and one tall
    antenna ending in a glowing signal bead, drawn from code.

    This crate only produces geometry (filled outlines and strokes with solid or
    gradient paint) for a given mood and moment in time. The app draws it with the
    GPU and the brand tool rasterizes the same shapes into icons, so both always
    match and the mascot scales to any size without blurring.
*/

mod dendri;
mod geometry;
pub mod theme;

pub use dendri::{
    body, bounds, draw, draw_icon, draw_pointer, Mood, Palette, Pose, BODY_CENTER, DESIGN_SIZE,
    POINTER_UNITS,
};
pub use geometry::{centroid, cubic, ellipse, Color, GradientStop, Paint, Point, Shape};
