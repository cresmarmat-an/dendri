use dendri_core::{Rgba, Shade, Theme};
use egui::{Color32, CornerRadius, FontFamily, FontId, Id, RichText, Stroke, TextStyle, Vec2};

use crate::fonts;

/// Longest frame a spring steps over at once, so a stall does not make it jump.
const MAX_FRAME_STEP: f32 = 1.0 / 20.0;
/// A smoothing time this many times shorter than the requested time settles in about that time.
const GLIDE_SETTLE_RATIO: f32 = 3.0;
/// Closer than this to the target, a glide snaps to it and stops asking for frames.
const GLIDE_REST: f32 = 1e-3;

/// One value following its target on a critically damped spring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub value: f32,
    velocity: f32,
}

impl Glide {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /** Advances by `dt` seconds toward `target`. `smoothing` is the spring's time
    constant. Uses the closed-form step, so it stays stable at any frame rate and
    never overshoots. */
    pub fn step(&mut self, target: f32, smoothing: f32, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let omega = 2.0 / smoothing.max(1e-4);
        let x = omega * dt;
        let decay = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        let change = self.value - target;
        let pull = (self.velocity + omega * change) * dt;
        self.velocity = (self.velocity - omega * pull) * decay;
        let next = target + (change + pull) * decay;
        // A spring that would cross the target lands on it instead.
        if (target - self.value > 0.0) == (next > target) {
            self.value = target;
            self.velocity = 0.0;
        } else {
            self.value = next;
        }
        if self.settled(target) {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    pub fn settled(&self, target: f32) -> bool {
        (self.value - target).abs() < GLIDE_REST && self.velocity.abs() < GLIDE_REST
    }
}

/// Theme tokens plus the motion preference, handed to everything that draws.
pub struct Look {
    pub theme: Theme,
    /// Which look `theme` is, light or dark.
    pub shade: Shade,
    pub reduce_motion: bool,
}

/// Converts a theme color to egui's premultiplied color.
pub fn color(rgba: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// The dark or light tone that reads best against `tint`.
pub fn contrasting(tint: Color32) -> Color32 {
    let [red, green, blue, _] = tint.to_srgba_unmultiplied();
    let linear = |channel: u8| (f32::from(channel) / 255.0).powf(2.2);
    let light = 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
    // Where black and white read equally well, by the usual contrast formula.
    const EVEN: f32 = 0.179;
    if light > EVEN {
        Color32::from_rgb(24, 20, 34)
    } else {
        Color32::from_rgb(252, 252, 255)
    }
}

/// Converts a theme radius to egui's whole-point corner radius.
pub fn radius(value: f32) -> CornerRadius {
    CornerRadius::same(value.clamp(0.0, f32::from(u8::MAX)) as u8)
}

impl Look {
    pub fn new(theme: Theme, shade: Shade, reduce_motion: bool) -> Self {
        Self {
            theme,
            shade,
            reduce_motion,
        }
    }

    /// Dendri's own look with nothing moving, for tests and pictures.
    #[cfg(test)]
    pub fn built_in(shade: Shade) -> Self {
        Self::new(Theme::built_in(shade), shade, true)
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

    /// Words that stand out in running text, such as the name of a setting.
    pub fn strong(&self, words: impl Into<String>) -> RichText {
        RichText::new(words)
            .family(fonts::strong())
            .color(self.ink())
    }

    /// The title of a card or a window, `size` points tall.
    pub fn heading(&self, words: impl Into<String>, size: f32) -> RichText {
        RichText::new(words)
            .family(fonts::heading())
            .size(size)
            .color(self.ink())
    }

    pub fn accent(&self) -> Color32 {
        color(self.theme.palette.accent)
    }

    /** Eases toward 1 while `on` holds and back to 0 after, over `seconds`, with a
    slow start and a soft landing rather than a constant speed. */
    pub fn ease(&self, ctx: &egui::Context, id: Id, on: bool, seconds: f32) -> f32 {
        ctx.animate_bool_with_time_and_easing(
            id,
            on,
            self.seconds(seconds),
            egui::emath::easing::cubic_in_out,
        )
    }

    /** Moves a value toward `target`, settling in about `seconds`. It follows a
    critically damped spring, so a target that changes mid-move bends the path
    smoothly instead of restarting it. */
    pub fn glide(&self, ctx: &egui::Context, id: Id, target: f32, seconds: f32) -> f32 {
        let seconds = self.seconds(seconds);
        if seconds <= 0.0 {
            ctx.data_mut(|data| data.insert_temp(id, Glide::at(target)));
            return target;
        }
        let dt = ctx
            .input(|input| input.stable_dt)
            .clamp(0.0, MAX_FRAME_STEP);
        let (value, moving) = ctx.data_mut(|data| {
            let glide = data.get_temp_mut_or_insert_with(id, || Glide::at(target));
            glide.step(target, seconds / GLIDE_SETTLE_RATIO, dt);
            (glide.value, !glide.settled(target))
        });
        if moving {
            ctx.request_repaint();
        }
        value
    }

    /** Moves a share from 0 to 1 one frame on, `seconds` for the whole way at a
    `pace` of 1 and back at a negative one. For a move that can turn around
    halfway. The first frame of a new window can take long, so a step is
    capped and nothing is skipped. */
    pub fn travel(&self, ctx: &egui::Context, share: f32, pace: f32, seconds: f32) -> f32 {
        let end = if pace > 0.0 { 1.0 } else { 0.0 };
        let seconds = self.seconds(seconds);
        if seconds <= 0.0 || share == end {
            return end;
        }
        ctx.request_repaint();
        let dt = ctx
            .input(|input| input.stable_dt)
            .clamp(0.0, MAX_FRAME_STEP);
        (share + dt * pace / seconds).clamp(0.0, 1.0)
    }

    /** Runs from 0 to 1 over `seconds` starting the first frame `id` is asked
    about, landing softly. For things arriving, such as a new bubble; unlike
    `ease`, it animates on the very first frame. */
    pub fn arrival(&self, ctx: &egui::Context, id: Id, seconds: f32) -> f32 {
        let seconds = self.seconds(seconds);
        if seconds <= 0.0 {
            return 1.0;
        }
        let now = ctx.input(|input| input.time);
        let born = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(id, || now));
        let progress = ((now - born) as f32 / seconds).clamp(0.0, 1.0);
        if progress < 1.0 {
            ctx.request_repaint();
        }
        egui::emath::easing::cubic_out(progress)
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
        let mut visuals = match self.shade {
            Shade::Light => egui::Visuals::light(),
            Shade::Dark => egui::Visuals::dark(),
        };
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
        fonts::install(ctx, scale);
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
                    FontId::new(scale.display, fonts::heading()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_colors_get_dark_partners_and_dark_ones_light() {
        assert!(contrasting(Color32::YELLOW).r() < 60);
        assert!(contrasting(Color32::WHITE).r() < 60);
        assert!(contrasting(Color32::BLACK).r() > 200);
        assert!(contrasting(Color32::from_rgb(120, 20, 160)).r() > 200);
    }

    fn run(seconds: f32, target: f32, fps: f32) -> (Glide, f32) {
        let mut glide = Glide::at(0.0);
        let mut elapsed = 0.0;
        while !glide.settled(target) && elapsed < 10.0 {
            glide.step(target, seconds / GLIDE_SETTLE_RATIO, 1.0 / fps);
            elapsed += 1.0 / fps;
        }
        (glide, elapsed)
    }

    #[test]
    fn glide_settles_near_the_requested_time_at_any_frame_rate() {
        for fps in [30.0, 60.0, 144.0, 240.0] {
            let (glide, elapsed) = run(0.45, 100.0, fps);
            assert_eq!(glide.value, 100.0);
            assert!(elapsed < 2.0, "{fps} fps took {elapsed}s");
        }
    }

    #[test]
    fn a_move_turns_around_where_it_is_and_reduced_motion_skips_it() {
        let ctx = egui::Context::default();
        let mut look = Look::built_in(Shade::Dark);
        look.reduce_motion = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            let on = look.travel(ctx, 0.5, 1.0, 0.6);
            let back = look.travel(ctx, on, -1.0, 0.6);
            assert!(on > 0.5 && on < 0.6, "one frame is a small step: {on}");
            assert!((back - 0.5).abs() < 1e-4, "it goes back the way it came");
            assert_eq!(look.travel(ctx, 0.999, 1.0, 0.6), 1.0);
            look.reduce_motion = true;
            assert_eq!(look.travel(ctx, 0.2, 1.0, 0.6), 1.0);
            assert_eq!(look.travel(ctx, 0.9, -1.0, 0.6), 0.0);
        });
        // Nothing is drawn, so the textures are not needed.
        output.textures_delta.clear();
    }

    #[test]
    fn glide_never_overshoots() {
        let mut glide = Glide::at(0.0);
        for _ in 0..600 {
            glide.step(1.0, 0.1, 1.0 / 144.0);
            assert!(glide.value <= 1.0);
        }
    }

    #[test]
    fn glide_ignores_empty_steps() {
        let mut glide = Glide::at(3.0);
        glide.step(9.0, 0.1, 0.0);
        assert_eq!(glide, Glide::at(3.0));
    }
}
