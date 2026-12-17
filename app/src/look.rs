use axon_core::{Rgba, Theme};
use egui::{Color32, CornerRadius, FontFamily, FontId, Id, Stroke, TextStyle, Vec2};

/// Theme tokens plus the motion preference, handed to everything that draws.
pub struct Look {
    pub theme: Theme,
    pub reduce_motion: bool,
}

/// Converts a theme color to egui's premultiplied color.
pub fn color(rgba: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// Converts a theme radius to egui's whole-point corner radius.
pub fn radius(value: f32) -> CornerRadius {
    CornerRadius::same(value.clamp(0.0, f32::from(u8::MAX)) as u8)
}

impl Look {
    pub fn new(theme: Theme, reduce_motion: bool) -> Self {
        Self {
            theme,
            reduce_motion,
        }
    }

    pub fn ink(&self) -> Color32 {
        color(self.theme.palette.ink)
    }

    pub fn ink_soft(&self) -> Color32 {
        color(self.theme.palette.ink_soft)
    }

    pub fn ink_faint(&self) -> Color32 {
        color(self.theme.palette.ink_faint)
    }

    pub fn accent(&self) -> Color32 {
        color(self.theme.palette.accent)
    }

    /// Eases toward 1 while `on` holds and back to 0 after, over `seconds`.
    pub fn ease(&self, ctx: &egui::Context, id: Id, on: bool, seconds: f32) -> f32 {
        ctx.animate_bool_with_time(id, on, self.seconds(seconds))
    }

    /// Moves a value toward `target` over `seconds`.
    pub fn glide(&self, ctx: &egui::Context, id: Id, target: f32, seconds: f32) -> f32 {
        ctx.animate_value_with_time(id, target, self.seconds(seconds))
    }

    /// Looping animations run on this clock; it stands still when motion is reduced.
    pub fn clock(&self, ctx: &egui::Context) -> f32 {
        if self.reduce_motion {
            return 0.0;
        }
        ctx.input(|input| input.time) as f32
    }

    fn seconds(&self, seconds: f32) -> f32 {
        if self.reduce_motion {
            0.0
        } else {
            seconds
        }
    }

    /// Applies the tokens to egui's built-in widgets so text fields and scroll bars match.
    pub fn apply(&self, ctx: &egui::Context) {
        let palette = &self.theme.palette;
        let control_radius = radius(self.theme.radius.control);
        let mut visuals = egui::Visuals::light();
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = color(palette.surface_raised);
        visuals.extreme_bg_color = color(palette.surface_sunken);
        visuals.faint_bg_color = color(palette.surface_sunken);
        visuals.code.bg_color = color(palette.surface_sunken);
        visuals.override_text_color = Some(color(palette.ink));
        visuals.hyperlink_color = color(palette.accent);
        visuals.selection.bg_fill = color(palette.accent_bright.faded(0.35));
        visuals.selection.stroke = Stroke::new(1.0, color(palette.accent));
        visuals.text_cursor.stroke = Stroke::new(2.0, color(palette.accent));
        visuals.window_corner_radius = radius(self.theme.radius.card);
        visuals.menu_corner_radius = radius(self.theme.radius.control);
        visuals.window_stroke = Stroke::new(1.0, color(palette.outline));
        // Round knobs, matching the toggles.
        visuals.handle_shape = egui::style::HandleShape::Circle;
        visuals.slider_trailing_fill = true;
        for (state, fill) in [
            (&mut visuals.widgets.noninteractive, palette.surface),
            (&mut visuals.widgets.inactive, palette.surface_sunken),
            (&mut visuals.widgets.hovered, palette.surface_raised),
            (&mut visuals.widgets.active, palette.surface_raised),
            (&mut visuals.widgets.open, palette.surface_raised),
        ] {
            state.bg_fill = color(fill);
            state.weak_bg_fill = color(fill);
            state.bg_stroke = Stroke::new(1.0, color(palette.outline));
            state.fg_stroke = Stroke::new(1.5, color(palette.ink));
            state.corner_radius = control_radius;
        }
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, color(palette.accent_bright));
        visuals.widgets.active.bg_stroke = Stroke::new(1.5, color(palette.accent));
        ctx.set_visuals(visuals);

        let scale = &self.theme.type_scale;
        let spacing = &self.theme.spacing;
        ctx.all_styles_mut(|style| {
            style.text_styles = [
                (
                    TextStyle::Small,
                    FontId::new(scale.small, FontFamily::Proportional),
                ),
                (
                    TextStyle::Body,
                    FontId::new(scale.body, FontFamily::Proportional),
                ),
                (
                    TextStyle::Button,
                    FontId::new(scale.body, FontFamily::Proportional),
                ),
                (
                    TextStyle::Heading,
                    FontId::new(scale.display, FontFamily::Proportional),
                ),
                (
                    TextStyle::Monospace,
                    FontId::new(scale.small + 1.0, FontFamily::Monospace),
                ),
            ]
            .into();
            style.spacing.item_spacing = Vec2::new(spacing.normal, spacing.tight + 2.0);
            style.spacing.button_padding = Vec2::new(spacing.normal + 2.0, spacing.tight);
            style.spacing.interact_size.y = scale.body + spacing.tight * 2.0 + 4.0;
            style.animation_time = if self.reduce_motion {
                0.0
            } else {
                self.theme.motion.fast
            };
        });
    }
}
