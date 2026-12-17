use axon_core::{MascotColors, Rgba};

use crate::{Color, Palette};

/// Converts a theme color into the mascot's float color.
pub fn color(rgba: Rgba) -> Color {
    Color::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// The mascot palette described by a theme.
pub fn palette(colors: &MascotColors) -> Palette {
    Palette {
        body_light: color(colors.body_light),
        body: color(colors.body),
        body_dark: color(colors.body_dark),
        limb: color(colors.limb),
        limb_light: color(colors.limb_light),
        spark: color(colors.spark),
        spark_core: color(colors.spark_core),
        eye: color(colors.eye),
        eye_shine: color(colors.eye_shine),
        cheek: color(colors.cheek),
        highlight: color(colors.highlight),
        ground: color(colors.ground),
        paused: color(colors.paused),
        error: color(colors.error),
        ring: color(colors.ring),
    }
}
