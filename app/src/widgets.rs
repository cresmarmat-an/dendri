/*!
    Axon's controls. Every control is raised off the page and reacts to the
    pointer: it lifts on hover, sinks when pressed and eases between states,
    with timings and colors from the theme.
*/

use axon_core::Rgba;
use egui::{
    Color32, CursorIcon, FontId, InnerResponse, Margin, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, WidgetText,
};

use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::paint::{self, Raised};

/// The color scheme of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// White surface, dark ink.
    Raised,
    /// The brand teal, for the main action.
    Accent,
    /// Navy, like freefall-style primary pills.
    Dark,
    Danger,
    /// No surface until hovered.
    Ghost,
}

const WHITE: Rgba = Rgba::new(255, 255, 255, 255);

/// Hover and press for a control, eased.
struct Feel {
    hover: f32,
    press: f32,
}

fn feel(ui: &Ui, look: &Look, response: &Response) -> Feel {
    let motion = &look.theme.motion;
    let ctx = ui.ctx();
    let hover = look.ease(
        ctx,
        response.id.with("hover"),
        response.hovered(),
        motion.fast,
    );
    let press = look.ease(
        ctx,
        response.id.with("press"),
        response.is_pointer_button_down_on(),
        motion.fast * 0.5,
    );
    Feel { hover, press }
}

impl Feel {
    fn lift(&self, look: &Look) -> f32 {
        self.hover * look.theme.motion.hover_lift - self.press * look.theme.motion.press_sink
    }
}

/// Top color, bottom color and ink for a tone at a hover amount.
fn tone_colors(look: &Look, tone: Tone, hover: f32) -> (Color32, Color32, Color32) {
    let palette = &look.theme.palette;
    let (top, bottom, ink) = match tone {
        Tone::Raised | Tone::Ghost => (palette.surface_raised, palette.surface_sunken, palette.ink),
        Tone::Accent => (palette.accent_bright, palette.accent, palette.accent_ink),
        Tone::Dark => (
            palette.button.mix(WHITE, 0.16),
            palette.button,
            palette.button_ink,
        ),
        Tone::Danger => (
            palette.danger.mix(WHITE, 0.18),
            palette.danger,
            palette.accent_ink,
        ),
    };
    let brighten = |rgba: Rgba| color(rgba.mix(WHITE, 0.12 * hover));
    (brighten(top), brighten(bottom), color(ink))
}

/// Keeps looping icon animations moving while the pointer is on them.
fn keep_alive(ui: &Ui, look: &Look, live: bool) {
    if live && !look.reduce_motion {
        ui.ctx().request_repaint();
    }
}

/// A round button with an animated icon.
pub fn icon_button(
    ui: &mut Ui,
    look: &Look,
    icon_id: &str,
    diameter: f32,
    tone: Tone,
    active: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let feel = feel(ui, look, &response);
    let active_amount = look.ease(
        ui.ctx(),
        response.id.with("active"),
        active,
        look.theme.motion.normal,
    );
    let lift = feel.lift(look);
    let (top, bottom, ink) = tone_colors(look, tone, feel.hover);
    let painter = ui.painter();
    if tone == Tone::Ghost {
        let fill = color(look.theme.palette.surface_sunken)
            .gamma_multiply(feel.hover.max(active_amount * 0.7));
        painter.circle_filled(rect.center(), diameter / 2.0, fill);
    } else {
        paint::raised(
            painter,
            look,
            &Raised {
                rect,
                corner: diameter / 2.0,
                top,
                bottom,
                lift,
            },
        );
    }
    let frame = IconFrame {
        rect: rect
            .shrink(diameter * 0.23)
            .translate(Vec2::new(0.0, -lift.max(0.0))),
        color: ink,
        accent: if tone == Tone::Accent {
            color(look.theme.palette.accent_ink)
        } else {
            look.accent()
        },
        hover: feel.hover,
        press: feel.press,
        active: active_amount,
        time: look.clock(ui.ctx()),
    };
    icon::paint(painter, icon_id, &frame);
    keep_alive(ui, look, response.hovered() || active);
    response
}

/// Lays out one line of text for painting.
fn galley(ui: &Ui, text: &str, size: f32, ink: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), ink)
}

/// A pill button with a label and an optional leading icon.
pub fn pill_button(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    icon_id: Option<&str>,
    tone: Tone,
) -> Response {
    let size = look.theme.type_scale.body;
    let (_, _, ink) = tone_colors(look, tone, 0.0);
    let text = galley(ui, label, size, ink);
    let height = (size * 2.5).round();
    let icon_space = if icon_id.is_some() {
        height * 0.55 + look.theme.spacing.tight
    } else {
        0.0
    };
    let width = text.size().x + icon_space + height * 0.9;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let feel = feel(ui, look, &response);
    let lift = feel.lift(look);
    let (top, bottom, ink) = tone_colors(look, tone, feel.hover);
    let painter = ui.painter();
    if tone == Tone::Ghost {
        let fill = color(look.theme.palette.surface_sunken).gamma_multiply(feel.hover);
        painter.rect_filled(rect, radius(height / 2.0), fill);
    } else {
        paint::raised(
            painter,
            look,
            &Raised {
                rect,
                corner: height / 2.0,
                top,
                bottom,
                lift,
            },
        );
    }
    let content = rect.translate(Vec2::new(0.0, -lift.max(0.0)));
    let mut cursor = content.left() + height * 0.45;
    if let Some(icon_id) = icon_id {
        let icon_rect = Rect::from_min_size(
            Pos2::new(cursor, content.center().y - height * 0.275),
            Vec2::splat(height * 0.55),
        );
        let frame = IconFrame {
            rect: icon_rect,
            color: ink,
            accent: look.accent(),
            hover: feel.hover,
            press: feel.press,
            active: 0.0,
            time: look.clock(ui.ctx()),
        };
        icon::paint(painter, icon_id, &frame);
        cursor += icon_space;
    }
    let text_pos = Pos2::new(cursor, content.center().y - text.size().y / 2.0);
    painter.galley(text_pos, text, ink);
    keep_alive(ui, look, response.hovered());
    response
}

/// An on/off switch whose knob slides across with an ease.
pub fn toggle(ui: &mut Ui, look: &Look, on: &mut bool) -> Response {
    let height = (look.theme.type_scale.body * 1.75).round();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(height * 1.75, height), Sense::click());
    let mut response = response.on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let palette = &look.theme.palette;
    let feel = feel(ui, look, &response);
    let amount = look.ease(
        ui.ctx(),
        response.id.with("on"),
        *on,
        look.theme.motion.normal,
    );
    let painter = ui.painter();
    let track_top = color(palette.surface_sunken.mix(palette.accent_bright, amount));
    let track_bottom = color(palette.surface_sunken.mix(palette.accent, amount));
    paint::vertical_gradient(painter, rect, height / 2.0, track_bottom, track_top);
    painter.rect_stroke(
        rect,
        radius(height / 2.0),
        Stroke::new(1.0, color(palette.outline)),
        StrokeKind::Inside,
    );
    let knob_size = height - 6.0;
    let knob_x = rect.left() + 3.0 + (rect.width() - knob_size - 6.0) * amount;
    let knob = Rect::from_min_size(Pos2::new(knob_x, rect.top() + 3.0), Vec2::splat(knob_size));
    let surface = Raised {
        rect: knob,
        corner: knob_size / 2.0,
        top: color(palette.surface_raised),
        bottom: color(palette.surface_sunken.mix(palette.surface_raised, 0.5)),
        lift: feel.lift(look) * 0.5,
    };
    paint::raised(painter, look, &surface);
    response
}

/** A row of choices in a sunken track, with a raised marker that slides to the
selected one. Returns true when the choice changed. */
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    look: &Look,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let size = look.theme.type_scale.body;
    let height = (size * 2.4).round();
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, label)| galley(ui, label, size, look.ink()))
        .collect();
    let segment = galleys.iter().map(|text| text.size().x).fold(0.0, f32::max) + height;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(segment * options.len() as f32 + 6.0, height),
        Sense::hover(),
    );
    let mut changed = false;
    let selected = options
        .iter()
        .position(|(value, _)| value == current)
        .unwrap_or(0);
    let slot = |index: usize| {
        Rect::from_min_size(
            Pos2::new(rect.left() + 3.0 + segment * index as f32, rect.top() + 3.0),
            Vec2::new(segment, height - 6.0),
        )
    };
    for (index, (value, _)) in options.iter().enumerate() {
        let id = response.id.with(index);
        let option = ui
            .interact(slot(index), id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if option.clicked() && *current != *value {
            *current = *value;
            changed = true;
        }
    }
    if !ui.is_rect_visible(rect) {
        return changed;
    }
    let palette = &look.theme.palette;
    let painter = ui.painter();
    painter.rect_filled(rect, radius(height / 2.0), color(palette.surface_sunken));
    painter.rect_stroke(
        rect,
        radius(height / 2.0),
        Stroke::new(1.0, color(palette.outline)),
        StrokeKind::Inside,
    );
    let target = options
        .iter()
        .position(|(value, _)| value == current)
        .unwrap_or(selected) as f32;
    let position = look.glide(
        ui.ctx(),
        response.id.with("marker"),
        target,
        look.theme.motion.normal,
    );
    let marker = Rect::from_min_size(
        Pos2::new(rect.left() + 3.0 + segment * position, rect.top() + 3.0),
        Vec2::new(segment, height - 6.0),
    );
    let surface = Raised {
        rect: marker,
        corner: (height - 6.0) / 2.0,
        top: color(palette.surface_raised),
        bottom: color(palette.surface_raised.mix(palette.surface_sunken, 0.4)),
        lift: 0.5,
    };
    paint::raised(painter, look, &surface);
    for (index, text) in galleys.into_iter().enumerate() {
        let area = slot(index);
        let ink = if (index as f32 - position).abs() < 0.5 {
            look.ink()
        } else {
            look.ink_soft()
        };
        painter.galley(area.center() - text.size() / 2.0, text, ink);
    }
    changed
}

/// A compact raised chip with text and a chevron that flips while `open`.
pub fn chip(ui: &mut Ui, look: &Look, leading_icon: &str, text: &str, open: bool) -> Response {
    let size = look.theme.type_scale.small + 1.0;
    let label = galley(ui, text, size, look.ink());
    let height = (size * 2.4).round();
    let icon_size = height * 0.6;
    let width = label.size().x + icon_size * 2.0 + height * 0.8;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let feel = feel(ui, look, &response);
    let open_amount = look.ease(
        ui.ctx(),
        response.id.with("open"),
        open,
        look.theme.motion.normal,
    );
    let lift = feel.lift(look) * 0.6;
    let (top, bottom, ink) = tone_colors(look, Tone::Raised, feel.hover);
    let painter = ui.painter();
    paint::raised(
        painter,
        look,
        &Raised {
            rect,
            corner: height / 2.0,
            top,
            bottom,
            lift,
        },
    );
    let content = rect.translate(Vec2::new(0.0, -lift.max(0.0)));
    let time = look.clock(ui.ctx());
    let lead = Rect::from_min_size(
        Pos2::new(
            content.left() + height * 0.3,
            content.center().y - icon_size / 2.0,
        ),
        Vec2::splat(icon_size),
    );
    let frame = IconFrame {
        rect: lead,
        color: ink,
        accent: look.accent(),
        hover: feel.hover,
        press: feel.press,
        active: 0.0,
        time,
    };
    icon::paint(painter, leading_icon, &frame);
    painter.galley(
        Pos2::new(
            lead.right() + 4.0,
            content.center().y - label.size().y / 2.0,
        ),
        label,
        ink,
    );
    let trail = Rect::from_min_size(
        Pos2::new(
            content.right() - height * 0.3 - icon_size,
            content.center().y - icon_size / 2.0,
        ),
        Vec2::splat(icon_size),
    );
    let frame = IconFrame {
        rect: trail,
        active: open_amount,
        ..frame
    };
    icon::paint(painter, "chevron", &frame);
    keep_alive(ui, look, response.hovered());
    response
}

/// Lays out content on a frosted card that fills the available width.
pub fn card<R>(
    ui: &mut Ui,
    look: &Look,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let background = ui.painter().add(Shape::Noop);
    let padding = look.theme.spacing.loose;
    let inner = egui::Frame::NONE
        .inner_margin(Margin::same(padding as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        });
    let feather = paint::pixel(ui.painter());
    ui.painter().set(
        background,
        Shape::Vec(paint::card_shapes(look, inner.response.rect, feather)),
    );
    inner
}

/// A sunken text box that glows with the accent color while focused.
pub fn text_field(ui: &mut Ui, look: &Look, edit: egui::TextEdit<'_>) -> Response {
    let background = ui.painter().add(Shape::Noop);
    let palette = &look.theme.palette;
    let padding = Margin::symmetric(
        look.theme.spacing.normal as i8,
        (look.theme.spacing.tight + 2.0) as i8,
    );
    let inner = egui::Frame::NONE.inner_margin(padding).show(ui, |ui| {
        ui.add(edit.frame(egui::Frame::NONE).text_color(look.ink()))
    });
    let field = inner.inner;
    let rect = inner.response.rect;
    let focus = look.ease(
        ui.ctx(),
        field.id.with("focus"),
        field.has_focus(),
        look.theme.motion.fast,
    );
    let corner = radius(look.theme.radius.control);
    let ring = Stroke::new(
        1.0 + focus,
        color(palette.outline.mix(palette.accent_bright, focus)),
    );
    let shapes = vec![
        Shape::rect_filled(
            rect.expand(3.0 * focus),
            radius(look.theme.radius.control + 3.0),
            color(palette.glow).gamma_multiply(0.5 * focus),
        ),
        Shape::rect_filled(
            rect,
            corner,
            color(
                palette
                    .surface_sunken
                    .mix(palette.surface_raised, focus * 0.6),
            ),
        ),
        Shape::rect_stroke(rect, corner, ring, StrokeKind::Inside),
    ];
    ui.painter().set(background, Shape::Vec(shapes));
    field
}

/// A section heading inside a page.
pub fn heading(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(look.theme.type_scale.title)
            .strong()
            .color(look.ink()),
    );
}

/// Secondary explanatory text that wraps.
pub fn caption(ui: &mut Ui, look: &Look, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .size(look.theme.type_scale.small + 0.5)
            .color(look.ink_soft()),
    );
}

/// A setting row: name and explanation on the left, the control on the right.
pub fn setting_row<R>(
    ui: &mut Ui,
    look: &Look,
    title: &str,
    detail: &str,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.add_space(look.theme.spacing.tight);
    ui.horizontal(|ui| {
        let control_width = ui.available_width() * 0.42;
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - control_width);
            ui.label(egui::RichText::new(title).color(look.ink()).strong());
            if !detail.is_empty() {
                caption(ui, look, detail);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
            .inner
    })
    .inner
}

/// A small glowing dot with a label, for statuses.
pub fn status_dot(ui: &mut Ui, tint: Color32, text: impl Into<WidgetText>) -> Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        paint::glow(ui.painter(), rect.center(), 8.0, tint.gamma_multiply(0.5));
        ui.painter().circle_filled(rect.center(), 3.5, tint);
        ui.label(text);
    })
    .response
}
