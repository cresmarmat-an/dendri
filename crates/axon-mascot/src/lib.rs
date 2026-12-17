/*!
    Ion, Axon's mascot: a small neuron with two dendrites and a signal tail, drawn
    from code.

    This crate only produces geometry (filled outlines and strokes with solid or
    gradient paint) for a given mood and moment in time. The app draws it with the
    GPU and the brand tool rasterizes the same shapes into icons, so both always
    match and the mascot scales to any size without blurring.
*/

mod geometry;
mod ion;
pub mod theme;

pub use geometry::{centroid, cubic, ellipse, Color, GradientStop, Paint, Point, Shape};
pub use ion::{bounds, draw, Mood, Palette, Pose, DESIGN_SIZE};
