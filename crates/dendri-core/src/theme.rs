/*
    Design tokens. The defaults live in `assets/theme.toml`, compiled into the
    binary; a `theme.toml` in the config folder can override any subset of keys.
    Widgets read every color, radius, duration and size from here.
*/

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Deserializer};
use thiserror::Error;

const DEFAULT_THEME: &str = include_str!("../../../assets/theme.toml");

#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("theme override {path} could not be read: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("theme is not valid TOML: {0}")]
    Parse(#[from] toml::de::Error),
}

/// An sRGB color with straight (unpremultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Same color with its alpha multiplied by `factor` (clamped to 0..=1).
    pub fn faded(self, factor: f32) -> Self {
        let alpha = (f32::from(self.a) * factor.clamp(0.0, 1.0)).round();
        Self {
            a: alpha as u8,
            ..self
        }
    }

    /// Linear blend towards `other` by `amount` (0 keeps self, 1 gives other).
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        let channel = |from: u8, to: u8| {
            (f32::from(from) + (f32::from(to) - f32::from(from)) * t).round() as u8
        };
        Self {
            r: channel(self.r, other.r),
            g: channel(self.g, other.g),
            b: channel(self.b, other.b),
            a: channel(self.a, other.a),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("colors are written as #RRGGBB or #RRGGBBAA, got {0:?}")]
pub struct ColorParseError(String);

impl FromStr for Rgba {
    type Err = ColorParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let fail = || ColorParseError(text.to_owned());
        let hex = text.strip_prefix('#').ok_or_else(fail)?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.is_ascii() {
            return Err(fail());
        }
        let byte =
            |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).map_err(|_| fail());
        let alpha = if hex.len() == 8 { byte(6)? } else { u8::MAX };
        Ok(Self::new(byte(0)?, byte(2)?, byte(4)?, alpha))
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "#{:02X}{:02X}{:02X}{:02X}",
            self.r, self.g, self.b, self.a
        )
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Palette {
    pub sky_top: Rgba,
    pub sky_bottom: Rgba,
    pub surface: Rgba,
    pub surface_raised: Rgba,
    pub surface_sunken: Rgba,
    pub ink: Rgba,
    pub ink_soft: Rgba,
    pub ink_faint: Rgba,
    pub outline: Rgba,
    pub accent: Rgba,
    pub accent_bright: Rgba,
    pub accent_ink: Rgba,
    pub button: Rgba,
    pub button_ink: Rgba,
    pub danger: Rgba,
    pub warning: Rgba,
    pub success: Rgba,
    pub driving: Rgba,
    pub shadow: Rgba,
    pub glow: Rgba,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Radius {
    pub window: f32,
    pub card: f32,
    pub control: f32,
    pub pill: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Shadow {
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub inner_highlight: Rgba,
}

/// Durations in seconds and motion distances in points.
#[derive(Debug, Clone, Deserialize)]
pub struct Motion {
    pub fast: f32,
    pub normal: f32,
    pub slow: f32,
    pub hover_lift: f32,
    pub press_sink: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TypeScale {
    pub small: f32,
    pub body: f32,
    pub title: f32,
    pub display: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Spacing {
    pub tight: f32,
    pub normal: f32,
    pub loose: f32,
    pub window_padding: f32,
    /// How far a scrolled list fades to clear at an edge it runs past.
    pub scroll_fade: f32,
}

/// How the pointer layer draws over other apps. Sizes in points, times in seconds.
#[derive(Debug, Clone, Deserialize)]
pub struct PointerStyle {
    pub ring_radius: f32,
    pub ring_width: f32,
    pub glow_radius: f32,
    pub ripple_radius: f32,
    pub ripple_seconds: f32,
    /// How long a drag or scroll trail stays.
    pub trail_seconds: f32,
    /// How fast the small Dendri walks, in points per second.
    pub walk_speed: f32,
    /// Longest a walk between two spots may take; far spots are walked to faster.
    pub walk_max_seconds: f32,
    /// Distance covered by one step, in points.
    pub step_points: f32,
    /** How long the small Dendri takes to push its hand down or get its grip once
    it arrives. The click or drag happens at the end of it. */
    pub press_in_seconds: f32,
    /// How long the pointer stays after the last action.
    pub linger_seconds: f32,
    pub box_width: f32,
    pub box_padding: f32,
    /// Opacity of a box's tint, 0 to 1.
    pub box_fill: f32,
    pub label_max_width: f32,
    /// Space between the pointer and its label.
    pub label_gap: f32,
    /// Height of the small Dendri that points, from its antenna bead to its feet.
    pub figure_size: f32,
    /** How far that Dendri leans clockwise, in degrees, so its pointing hand is
    up and to the left like a system pointer and its body stays clear of the spot. */
    pub figure_tilt_degrees: f32,
    /// How far the resting pointer bobs up and down.
    pub bob_points: f32,
    /// Bobs per second while the pointer rests.
    pub bob_hz: f32,
    /// Most the pointer leans, in degrees, while it travels.
    pub tilt_degrees: f32,
    /// Degrees the pointer leans for each point it still has to travel.
    pub tilt_per_point: f32,
}

/// Colors for the Dendri mascot.
#[derive(Debug, Clone, Deserialize)]
pub struct MascotColors {
    pub body_light: Rgba,
    pub body: Rgba,
    pub body_dark: Rgba,
    pub rim: Rgba,
    pub rim_light: Rgba,
    pub blush: Rgba,
    pub limb: Rgba,
    pub limb_light: Rgba,
    pub spark: Rgba,
    pub spark_core: Rgba,
    pub eye: Rgba,
    pub eye_shine: Rgba,
    pub highlight: Rgba,
    pub ground: Rgba,
    pub paused: Rgba,
    pub error: Rgba,
    pub ring: Rgba,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Theme {
    pub palette: Palette,
    pub radius: Radius,
    pub shadow: Shadow,
    pub motion: Motion,
    #[serde(rename = "type")]
    pub type_scale: TypeScale,
    pub spacing: Spacing,
    pub pointer: PointerStyle,
    pub mascot: MascotColors,
}

impl Theme {
    /// The built-in theme.
    pub fn built_in() -> Self {
        Self::from_layers(&[])
            .unwrap_or_else(|error| panic!("assets/theme.toml is invalid: {error}"))
    }

    /// The built-in theme with the user's override file applied, if it exists.
    pub fn load(override_file: &Path) -> Result<Self, ThemeError> {
        match std::fs::read_to_string(override_file) {
            Ok(text) => Self::from_layers(&[&text]),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::built_in()),
            Err(source) => Err(ThemeError::Read {
                path: override_file.display().to_string(),
                source,
            }),
        }
    }

    /// Applies each TOML layer over the defaults, later layers winning.
    pub fn from_layers(layers: &[&str]) -> Result<Self, ThemeError> {
        let mut merged: toml::Table = toml::from_str(DEFAULT_THEME)?;
        for layer in layers {
            let overrides: toml::Table = toml::from_str(layer)?;
            merge(&mut merged, overrides);
        }
        Ok(toml::Value::Table(merged).try_into()?)
    }
}

fn merge(base: &mut toml::Table, overrides: toml::Table) {
    for (key, value) in overrides {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                merge(existing, incoming)
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_theme_parses() {
        let theme = Theme::built_in();
        assert!(theme.radius.window > 0.0);
        assert!(theme.motion.fast < theme.motion.slow);
    }

    #[test]
    fn colors_parse_with_and_without_alpha() {
        assert_eq!(
            "#102030".parse::<Rgba>().unwrap(),
            Rgba::new(16, 32, 48, 255)
        );
        assert_eq!(
            "#10203040".parse::<Rgba>().unwrap(),
            Rgba::new(16, 32, 48, 64)
        );
        assert!("102030".parse::<Rgba>().is_err());
        assert!("#12345".parse::<Rgba>().is_err());
        assert!("#GG0000".parse::<Rgba>().is_err());
        assert!("#ééé".parse::<Rgba>().is_err());
    }

    #[test]
    fn color_display_round_trips() {
        let color = Rgba::new(1, 2, 3, 4);
        assert_eq!(color.to_string().parse::<Rgba>().unwrap(), color);
    }

    #[test]
    fn overrides_replace_only_named_keys() {
        let theme = Theme::from_layers(&["[palette]\naccent = \"#FF0000\"\n"]).unwrap();
        assert_eq!(theme.palette.accent, Rgba::new(255, 0, 0, 255));
        assert_eq!(theme.palette.ink, Theme::built_in().palette.ink);
    }

    #[test]
    fn bad_override_is_reported() {
        assert!(Theme::from_layers(&["[palette]\naccent = \"red\"\n"]).is_err());
    }

    #[test]
    fn mix_and_fade_clamp() {
        let black = Rgba::new(0, 0, 0, 255);
        let white = Rgba::new(255, 255, 255, 255);
        assert_eq!(black.mix(white, 2.0), white);
        assert_eq!(black.mix(white, -1.0), black);
        assert_eq!(white.faded(0.5).a, 128);
    }
}
