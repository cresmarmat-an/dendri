/*!
    Dendri's fonts. Every window, bubble, label and drawing takes its letters
    from here: Urbanist, one file that holds every weight, with the weights
    named in the `[type]` part of the theme. Code and commands use Hack.
*/

use std::sync::Arc;

use dendri_core::TypeScale;
use egui::epaint::text::VariationCoords;
use egui::{FontData, FontDefinitions, FontFamily, FontTweak};

/// Version 1.330, as its own repository ships it: github.com/coreyhu/Urbanist.
const URBANIST: &[u8] = include_bytes!("../../assets/fonts/Urbanist.ttf");
/// The font's own name for how heavy its letters are.
const WEIGHT_AXIS: &[u8; 4] = b"wght";
/// egui's fixed-width font, also the first built-in font with a peso sign.
const HACK: &str = "Hack";

/// Titles of windows, pages and cards.
pub fn heading() -> FontFamily {
    FontFamily::Name("heading".into())
}

/// Names of settings and other words that stand out in running text.
pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

/// Makes `ctx` write with Dendri's fonts. Does nothing when they are already in place.
pub fn install(ctx: &egui::Context, scale: &TypeScale) {
    ctx.set_fonts(definitions(scale));
}

/** Urbanist in each weight, then egui's own fonts for the letters it lacks, such
as Greek, Cyrillic and the peso sign. What none of them has, such as Chinese,
Arabic and emoji, comes from the fonts of the computer. */
fn definitions(scale: &TypeScale) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut others = fonts.families[&FontFamily::Proportional].clone();
    others.push(HACK.to_owned());
    for (family, weight) in [
        (FontFamily::Proportional, scale.weight),
        (strong(), scale.strong_weight),
        (heading(), scale.heading_weight),
    ] {
        let name = format!("Urbanist {weight}");
        let data = FontData::from_static(URBANIST).tweak(FontTweak {
            coords: VariationCoords::new([(WEIGHT_AXIS, weight)]),
            ..FontTweak::default()
        });
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let chain = std::iter::once(name).chain(others.iter().cloned());
        fonts.families.insert(family, chain.collect());
    }
    fonts
}

#[cfg(test)]
mod tests {
    use dendri_core::{Shade, Theme};
    use egui::{Color32, FontId, RawInput};

    use super::*;

    /// Runs `check` with Dendri's fonts in place.
    fn with_fonts<T>(ctx: &egui::Context, check: impl FnOnce(&mut egui::Ui) -> T) -> T {
        install(ctx, &Theme::built_in(Shade::Light).type_scale);
        let mut check = Some(check);
        let mut found = None;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            if let Some(check) = check.take() {
                found = Some(check(ui));
            }
        });
        output.textures_delta.clear();
        found.expect("one frame was drawn")
    }

    fn families() -> [FontFamily; 3] {
        [FontFamily::Proportional, strong(), heading()]
    }

    #[test]
    fn names_and_titles_are_heavier_than_running_text() {
        let widths = with_fonts(&egui::Context::default(), |ui| {
            families().map(|family| {
                let font = FontId::new(14.0, family);
                let text = "What Dendri finds on this computer".to_owned();
                let line = ui.painter().layout_no_wrap(text, font, Color32::BLACK);
                line.size().x
            })
        });
        assert!(widths.is_sorted_by(|one, next| one < next), "{widths:?}");
    }

    #[test]
    fn every_letter_dendri_writes_is_built_in() {
        let filipino = include_str!("../../assets/languages/fil.toml");
        let others = "₱1,500 ₩ ₹ € ñÑ áéíóú “” ‘’ … • · – ½ ° → ← ↑ ↓ ■ ▲ ● Łódź Привет Γειά";
        let missing: Vec<char> = with_fonts(&egui::Context::default(), |ui| {
            ui.fonts_mut(|fonts| {
                let written = filipino.chars().chain(others.chars());
                written
                    .filter(|letter| !letter.is_control())
                    .filter(|letter| {
                        families().iter().any(|family| {
                            !fonts.has_glyph(&FontId::new(14.0, family.clone()), *letter)
                        })
                    })
                    .collect()
            })
        });
        assert!(missing.is_empty(), "{missing:?}");
    }

    /// An answer can hold any script, and Windows has a font for each of these.
    #[cfg(windows)]
    #[test]
    fn other_scripts_and_emoji_come_from_windows() {
        let ctx = egui::Context::default();
        ctx.add_font_provider(Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        let missing: Vec<char> = with_fonts(&ctx, |ui| {
            ui.fonts_mut(|fonts| {
                "中文日本語한국어العربيةעבריתไทย✓★😀👍🎉"
                    .chars()
                    .filter(|letter| !fonts.has_glyph(&FontId::proportional(14.0), *letter))
                    .collect()
            })
        });
        assert!(missing.is_empty(), "{missing:?}");
    }
}
