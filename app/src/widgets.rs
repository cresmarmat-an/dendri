/*!
    Dendri's controls. Every control is raised off the page and reacts to the
    pointer: it lifts on hover, sinks when pressed and eases between states,
    with timings and colors from the theme.
*/

use dendri_core::i18n::{t, Words};
use dendri_core::Rgba;
use egui::{
    Color32, CursorIcon, FontId, InnerResponse, Margin, Pos2, Rect, Response, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2,
};

use crate::edge_mask::{self, EdgeMask};
use crate::goo::Skin;
use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::paint::{self, Raised};
use crate::settings_search;

/// The color scheme of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// White surface, dark ink.
    Raised,
    /// Dendri's violet, for the main action.
    Accent,
    /// Navy primary pills, the strongest control on a light surface.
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
        Tone::Accent => (
            palette.accent.mix(WHITE, 0.16),
            palette.accent,
            palette.accent_ink,
        ),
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

/// The fill of a control of this tone while nobody touches it.
pub fn skin(look: &Look, tone: Tone) -> Skin {
    let (top, bottom, _) = tone_colors(look, tone, 0.0);
    Skin { top, bottom }
}

/// Keeps looping icon animations moving while the pointer is on them.
fn keep_alive(ui: &Ui, look: &Look, live: bool) {
    if live && !look.reduce_motion {
        ui.ctx().request_repaint();
    }
}

/// How a feed bubble is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleTint {
    /// Plain white, for what Dendri says and does.
    Plain,
    /// A soft accent edge, for a question waiting on the user.
    Ask,
    /// A soft warning edge, for problems.
    Problem,
    /// A soft orange edge, while Dendri drives without asking.
    Driving,
}

/** An opaque, rounded speech bubble that sizes to its content, at most
`max_width` wide, and floats on a small shadow. It hugs the side the layout
aligns to. `appear` runs 0 to 1 as the bubble arrives: it rises into place and
fades in. */
pub fn bubble<R>(
    ui: &mut Ui,
    look: &Look,
    tint: BubbleTint,
    appear: f32,
    max_width: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let appear = appear.clamp(0.0, 1.0);
    let rise = (1.0 - appear) * look.theme.spacing.normal;
    let padding = Margin::symmetric(
        (look.theme.spacing.normal + 4.0) as i8,
        (look.theme.spacing.tight + 2.0) as i8,
    );
    let full = ui.available_rect_before_wrap();
    let width = max_width.min(full.width());
    let left = if ui.layout().horizontal_align() == egui::Align::Max {
        full.right() - width
    } else {
        full.left()
    };
    let room = Rect::from_min_max(
        Pos2::new(left, full.top()),
        Pos2::new(left + width, full.bottom()),
    )
    .translate(Vec2::new(0.0, rise));
    let mut scope = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(*ui.layout()));
    scope.multiply_opacity(appear);
    let background = scope.painter().add(Shape::Noop);
    let inner = egui::Frame::NONE
        .inner_margin(padding)
        .show(&mut scope, add_contents);
    let rect = inner.response.rect;
    let corner = (rect.height() / 2.0).min(look.theme.radius.card + 2.0);
    let palette = &look.theme.palette;
    let edge = match tint {
        BubbleTint::Plain => color(palette.outline),
        BubbleTint::Ask => look.accent().gamma_multiply(0.55),
        BubbleTint::Problem => color(palette.danger).gamma_multiply(0.5),
        BubbleTint::Driving => color(palette.driving).gamma_multiply(0.6),
    };
    let (top, bottom) = paint::card_colors(look);
    let shadow = paint::raised_shadow(look, 0.5);
    let shapes = vec![
        shadow.as_shape(rect, radius(corner)).into(),
        paint::gradient_shape(rect, corner, top, bottom, paint::pixel(scope.painter())),
        Shape::rect_stroke(
            rect,
            radius(corner),
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        ),
    ];
    scope.painter().set(background, Shape::Vec(shapes));
    // The bubble takes its settled place in the layout, so bubbles below it do not jump.
    ui.advance_cursor_after_rect(rect.translate(Vec2::new(0.0, -rise)));
    inner
}

/**
    The prompt bar's text field, drawn as a raised pill whose outline glows
    while focused. `height` is the room the row gives it this frame and
    `line_height` the room for one line, which sets its rounding and padding.
    The text wraps and scrolls inside once it is taller than `height`. Returns
    the field and the height its text wants, for the next frame's row.
*/
pub fn field_pill(
    ui: &mut Ui,
    look: &Look,
    line_height: f32,
    height: f32,
    edit: egui::TextEdit<'_>,
) -> (Response, f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let background = ui.painter().add(Shape::Noop);
    /* The text box is held to its text's own height (see the scope below), so
    one line sits exactly in the middle of the pill. */
    let text_line = ui.text_style_height(&egui::TextStyle::Body);
    let padding = ((line_height - text_line) / 2.0).max(0.0);
    let text_rect = rect.shrink2(Vec2::new(look.theme.spacing.loose, padding));
    let scrolled = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            // Without this the box takes the theme's control height and pushes the text down.
            ui.spacing_mut().interact_size.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("dendri-field-scroll")
                .max_height(text_rect.height())
                .auto_shrink([false, true])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add(
                        edit.frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .align(egui::Align2::LEFT_CENTER)
                            .text_color(look.ink())
                            .desired_width(text_rect.width())
                            .desired_rows(1),
                    )
                })
        },
    );
    let field = scrolled.inner.inner;
    // One line keeps the field exactly `line_height`, as tall as the buttons beside it.
    let text_height = scrolled.inner.content_size.y;
    let wanted = if text_height <= text_line + 1.0 {
        line_height
    } else {
        text_height + padding * 2.0
    };
    let corner = line_height.min(height) / 2.0;
    pill_chrome(ui, look, background, rect, corner, &field, field.hovered());
    (field, wanted)
}

/** Paints a raised text pill into `background`: shadow, a soft glow and an
accent outline while `field` has focus, and a lift on `hovered`. */
fn pill_chrome(
    ui: &Ui,
    look: &Look,
    background: egui::layers::ShapeIdx,
    rect: Rect,
    corner: f32,
    field: &Response,
    hovered: bool,
) {
    let focus = look.ease(
        ui.ctx(),
        field.id.with("focus"),
        field.has_focus(),
        look.theme.motion.fast,
    );
    let hover = look.ease(
        ui.ctx(),
        field.id.with("hover"),
        hovered,
        look.theme.motion.fast,
    );
    let palette = &look.theme.palette;
    let (top, bottom) = paint::card_colors(look);
    let shadow = paint::raised_shadow(look, hover + focus);
    let ring = Stroke::new(
        1.0 + focus,
        color(palette.outline.mix(palette.accent_bright, focus)),
    );
    let shapes = vec![
        shadow.as_shape(rect, radius(corner)).into(),
        Shape::rect_filled(
            rect.expand(3.0 * focus),
            radius(corner + 3.0),
            color(palette.glow).gamma_multiply(0.45 * focus),
        ),
        paint::gradient_shape(rect, corner, top, bottom, paint::pixel(ui.painter())),
        Shape::rect_stroke(rect, radius(corner), ring, StrokeKind::Inside),
    ];
    ui.painter().set(background, Shape::Vec(shapes));
}

/// Size of the search pill's clear button.
const CLEAR_BUTTON: f32 = 22.0;

/**
    A search box drawn as a raised pill filling `rect`: a magnifier on the
    left, the text centred in the middle and a clear button on the right while
    there is text. A click anywhere on it puts the cursor in the text. Returns
    the text field.
*/
pub fn search_pill(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id_salt: &str,
    query: &mut String,
    hint: &'static str,
) -> Response {
    let background = ui.painter().add(Shape::Noop);
    let area = ui.interact(rect, ui.scope_id().with((id_salt, "area")), Sense::click());
    let spacing = &look.theme.spacing;
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Vec2::splat(18.0),
    );
    let clear_rect = (!query.is_empty()).then(|| {
        Rect::from_center_size(
            Pos2::new(
                rect.right() - spacing.normal - CLEAR_BUTTON / 2.0,
                rect.center().y,
            ),
            Vec2::splat(CLEAR_BUTTON),
        )
    });
    let text_right = clear_rect.map_or(rect.right() - spacing.loose, |clear| {
        clear.left() - spacing.tight
    });
    let text_line = ui.text_style_height(&egui::TextStyle::Body);
    let text_rect = Rect::from_min_max(
        Pos2::new(icon_rect.right() + 10.0, rect.center().y - text_line / 2.0),
        Pos2::new(text_right, rect.center().y + text_line / 2.0),
    );
    let field = ui
        .scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
            // The field takes its text's own height, so the text sits in the middle.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.add(
                egui::TextEdit::singleline(query)
                    .id_salt(id_salt)
                    .hint_text(t(hint))
                    .frame(egui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .text_color(look.ink())
                    .desired_width(text_rect.width()),
            )
        })
        .inner;
    if area.clicked() {
        field.request_focus();
    }
    if let Some(clear_rect) = clear_rect {
        let clear = ui
            .scope_builder(egui::UiBuilder::new().max_rect(clear_rect), |ui| {
                icon_button(ui, look, "close", CLEAR_BUTTON, Tone::Ghost, false)
            })
            .inner;
        if clear.on_hover_text(t("Clear")).clicked() {
            query.clear();
            field.request_focus();
        }
    }
    let hovered = area.hovered() || field.hovered();
    let active = !query.is_empty() || field.has_focus();
    let hover = look.ease(
        ui.ctx(),
        field.id.with("icon-hover"),
        hovered,
        look.theme.motion.fast,
    );
    let frame = IconFrame {
        rect: icon_rect,
        color: if active { look.ink() } else { look.ink_soft() },
        accent: look.accent(),
        hover,
        press: 0.0,
        active: look.ease(
            ui.ctx(),
            field.id.with("icon-active"),
            active,
            look.theme.motion.fast,
        ),
        time: look.clock(ui.ctx()),
    };
    icon::paint(ui.painter(), "search", &frame);
    pill_chrome(
        ui,
        look,
        background,
        rect,
        look.theme.radius.control,
        &field,
        hovered,
    );
    area.on_hover_cursor(egui::CursorIcon::Text);
    field
}

/** Expanding rings around a round control while it is live, such as the voice
button while Dendri listens. */
pub fn ripples(ui: &Ui, look: &Look, center: Pos2, radius_at_rest: f32, live: f32) {
    if live <= 0.01 {
        return;
    }
    let time = look.clock(ui.ctx());
    let tint = look.accent();
    for ring in 0..RIPPLE_RINGS {
        let phase = (time * RIPPLE_SPEED + ring as f32 / RIPPLE_RINGS as f32).fract();
        let reach = radius_at_rest * (1.0 + RIPPLE_REACH * phase);
        let alpha = live * (1.0 - phase) * 0.5;
        ui.painter()
            .circle_stroke(center, reach, Stroke::new(1.5, tint.gamma_multiply(alpha)));
    }
    keep_alive(ui, look, true);
}

/// Rings around a live control, how fast they travel and how far they reach.
const RIPPLE_RINGS: usize = 2;
const RIPPLE_SPEED: f32 = 0.9;
const RIPPLE_REACH: f32 = 0.55;
/// How strongly the rings show while the microphone only waits for the wake phrase.
pub const WAITING_RIPPLES: f32 = 0.35;

/** A small round accent badge with an icon, painted over what is already drawn,
such as the mic on Dendri while the microphone is open. `live` sets how strongly
rings travel out from it. */
pub fn badge(ui: &Ui, look: &Look, icon_id: &str, rect: Rect, live: f32) {
    let (top, bottom, ink) = tone_colors(look, Tone::Accent, 0.0);
    let painter = ui.painter();
    paint::raised(
        painter,
        look,
        &Raised {
            rect,
            corner: rect.width() / 2.0,
            top,
            bottom,
            lift: 0.0,
        },
    );
    let frame = IconFrame {
        rect: rect.shrink(rect.width() * 0.23),
        color: ink,
        accent: color(look.theme.palette.accent_ink),
        hover: 0.0,
        press: 0.0,
        active: live,
        time: look.clock(ui.ctx()),
    };
    icon::paint(painter, icon_id, &frame);
    ripples(ui, look, rect.center(), rect.width() / 2.0, live);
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
    round_button(ui, look, diameter, tone, active, |painter, frame| {
        icon::paint(painter, icon_id, frame);
    })
}

/// A round button that shows what `paint` draws, such as a color to pick.
pub fn round_button(
    ui: &mut Ui,
    look: &Look,
    diameter: f32,
    tone: Tone,
    active: bool,
    paint: impl FnOnce(&egui::Painter, &IconFrame),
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
        crate::paint::raised(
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
    paint(painter, &frame);
    keep_alive(ui, look, response.hovered() || active);
    response
}

/// Lays out one line of text for painting.
fn galley(ui: &Ui, text: &str, size: f32, ink: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), ink)
}

/// How big `pill_button` draws a pill that says `shown`.
pub fn pill_size(ui: &Ui, look: &Look, shown: &str, icon_id: Option<&str>) -> Vec2 {
    let size = look.theme.type_scale.body;
    let height = (size * 2.5).round();
    let text = galley(ui, shown, size, look.ink());
    let width = text.size().x + pill_icon_space(look, icon_id, height) + height * 0.9;
    Vec2::new(width, height)
}

/** Starts a new row when a pill that says `label` does not fit in what is left
of this one. A wrapping row does this by itself, but not for a pill inside
another area, such as one that can be disabled. */
pub fn make_room(ui: &mut Ui, look: &Look, label: &str, icon_id: &str) {
    let needed = pill_size(ui, look, t(label), Some(icon_id)).x;
    if ui.available_size_before_wrap().x < needed {
        ui.end_row();
    }
}

fn pill_icon_space(look: &Look, icon_id: Option<&str>, height: f32) -> f32 {
    if icon_id.is_some() {
        height * 0.55 + look.theme.spacing.tight
    } else {
        0.0
    }
}

/// A pill button with a label and an optional leading icon.
pub fn pill_button<'a>(
    ui: &mut Ui,
    look: &Look,
    label: impl Into<Words<'a>>,
    icon_id: Option<&str>,
    tone: Tone,
) -> Response {
    let label = label.into();
    let wanted = pill_size(ui, look, label.shown(), icon_id);
    let height = wanted.y;
    let size = look.theme.type_scale.body;
    let icon_space = pill_icon_space(look, icon_id, height);
    let (_, _, ink) = tone_colors(look, tone, 0.0);
    let text = galley(ui, label.shown(), size, ink);
    let (rect, response) = ui.allocate_exact_size(wanted, Sense::click());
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
/// Set while a control has a whole line to itself, so a set of choices may shrink its text to fit.
fn may_shrink_id() -> egui::Id {
    egui::Id::unique("dendri-choices-may-shrink")
}

/// Smallest text a set of choices shrinks to, as a share of the body text.
const SMALLEST_CHOICE_TEXT: f32 = 0.72;

pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    look: &Look,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let body = look.theme.type_scale.body;
    let height = (body * 2.4).round();
    let widest = |size: f32| {
        options
            .iter()
            .map(|(_, label)| galley(ui, t(label), size, look.ink()).size().x)
            .fold(0.0, f32::max)
    };
    /* Smaller text, down to a floor, keeps every choice inside a narrow window.
    Only once the choices have a line of their own: beside a setting's words
    they keep full size, and the row moves them under the words instead. */
    let room = (ui.available_width() - 6.0) / options.len().max(1) as f32 - height;
    let may_shrink = ui.data(|data| data.get_temp::<bool>(may_shrink_id()).unwrap_or(false));
    let size = if may_shrink && widest(body) > room {
        (body * room / widest(body).max(1.0)).max(body * SMALLEST_CHOICE_TEXT)
    } else {
        body
    };
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, label)| galley(ui, t(label), size, look.ink()))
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

/// Lays out content on an opaque raised card that fills the available width.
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
        /* The field takes its text's own height and the frame's even padding
        does the rest, so a single line sits in the middle of the box instead
        of at the top of a control-height field. */
        ui.spacing_mut().interact_size.y = 0.0;
        ui.add(
            edit.frame(egui::Frame::NONE)
                .margin(Margin::ZERO)
                .text_color(look.ink()),
        )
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

/// A section heading inside a page. Settings search can find it.
pub fn heading<'a>(ui: &mut Ui, look: &Look, text: impl Into<Words<'a>>) {
    let text = text.into();
    let background = ui.painter().add(Shape::Noop);
    let response = ui.label(look.heading(text.shown(), look.theme.type_scale.title));
    let glow = settings_search::note(ui, &text, &"".into(), response.rect);
    found_glow(ui, look, background, response.rect, glow);
}

/// How prominent a fold's heading is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    /// A section heading, which settings search finds.
    Section,
    /// A smaller line over a list, such as a provider's models, which search skips.
    List,
}

/// What a fold's heading shows and whether the fold is open.
pub struct FoldHeading<'a> {
    /// Unique among the folds on a page; it names the fold's click area.
    pub key: &'a str,
    pub kind: FoldKind,
    pub title: Words<'a>,
    pub detail: Words<'a>,
    /// The state the caller keeps.
    pub open: bool,
}

/** A heading that folds what is under it open or shut, with a chevron that
turns as it opens. The whole row is the click target. The return says whether the
caller's open state should flip.

Folded content is still drawn where nothing shows while settings search
builds its index, so search finds every setting inside, and a search result
that points into a folded part opens it. */
pub fn fold<R>(
    ui: &mut Ui,
    look: &Look,
    heading: FoldHeading<'_>,
    header_extra: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> (bool, Option<R>) {
    let FoldHeading {
        key,
        kind,
        title,
        detail,
        open,
    } = heading;
    let background = ui.painter().add(Shape::Noop);
    let title_size = match kind {
        FoldKind::Section => look.theme.type_scale.title,
        FoldKind::List => look.theme.type_scale.body,
    };
    // The words wrap beside whatever the caller puts on the right, so the row never widens the card.
    let (left, _) = egui::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| {
            let chevron_size = Vec2::splat(title_size + 4.0);
            let (space, _) = ui.allocate_exact_size(chevron_size, Sense::hover());
            let mut title_top = space.top();
            let words = ui.vertical(|ui| {
                title_top = ui
                    .add(
                        egui::Label::new(match kind {
                            FoldKind::Section => look.heading(title.shown(), title_size),
                            FoldKind::List => look.strong(title.shown()).size(title_size),
                        })
                        .wrap(),
                    )
                    .rect
                    .top();
                if !detail.is_empty() {
                    settings_search::note_caption(ui, &detail);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(detail.shown())
                                .size(look.theme.type_scale.small + 0.5)
                                .color(look.ink_soft()),
                        )
                        .wrap(),
                    );
                }
            });
            // The chevron sits on the title's first line, however many lines follow.
            let first_line =
                ui.fonts_mut(|fonts| fonts.row_height(&FontId::proportional(title_size)));
            let chevron_rect = Rect::from_center_size(
                Pos2::new(space.center().x, title_top + first_line / 2.0),
                chevron_size,
            );
            (chevron_rect, words.response.rect)
        },
        header_extra,
    );
    let row_rect = left.1.union(left.0);
    let (chevron_rect, words_rect) = left;
    let click = ui.interact(row_rect, ui.scope_id().with(("fold", key)), Sense::click());
    let click = click.on_hover_cursor(CursorIcon::PointingHand);
    let hover = look.ease(
        ui.ctx(),
        click.id.with("hover"),
        click.hovered(),
        look.theme.motion.fast,
    );
    let turned = look.ease(
        ui.ctx(),
        click.id.with("open"),
        open,
        look.theme.motion.normal,
    );
    icon::paint(
        ui.painter(),
        "chevron",
        &IconFrame {
            rect: chevron_rect,
            color: look.ink_soft(),
            accent: look.accent(),
            hover,
            press: 0.0,
            active: turned,
            time: look.clock(ui.ctx()),
        },
    );
    if kind == FoldKind::Section {
        let glow = settings_search::note(ui, &title, &detail, words_rect);
        found_glow(ui, look, background, words_rect, glow);
    }
    let mut flip = click.clicked();
    if open {
        ui.add_space(look.theme.spacing.tight);
        return (flip, Some(body(ui)));
    }
    if settings_search::recording(ui) {
        body(&mut settings_search::hidden_child(ui));
    } else if let Some(target) = settings_search::pending_target(ui) {
        if settings_search::holds_target(ui, &target, |hidden| {
            body(hidden);
        }) {
            flip = true;
            ui.ctx().request_repaint();
        }
    }
    (flip, None)
}

/// Secondary explanatory text that wraps. Search finds it with the heading above it.
pub fn caption<'a>(ui: &mut Ui, look: &Look, text: impl Into<Words<'a>>) {
    let text = text.into();
    settings_search::note_caption(ui, &text);
    ui.label(
        egui::RichText::new(text.shown())
            .size(look.theme.type_scale.small + 0.5)
            .color(look.ink_soft()),
    );
}

/** A spinner beside caption lines saying what is under way. The spinner is as
tall as one caption line and sits beside the first. */
pub fn working(ui: &mut Ui, look: &Look, lines: &[String]) {
    let caption_size = look.theme.type_scale.small + 0.5;
    let line = ui.fonts_mut(|fonts| fonts.row_height(&FontId::proportional(caption_size)));
    ui.horizontal_top(|ui| {
        ui.add(egui::Spinner::new().size(line));
        ui.vertical(|ui| {
            for text in lines {
                caption(ui, look, text);
            }
        });
    });
}

/// Lights up what a settings search just opened, behind it, fading with `glow`.
fn found_glow(ui: &Ui, look: &Look, background: egui::layers::ShapeIdx, rect: Rect, glow: f32) {
    if glow <= 0.0 {
        return;
    }
    let palette = &look.theme.palette;
    ui.painter().set(
        background,
        Shape::rect_filled(
            rect.expand(look.theme.spacing.tight),
            radius(look.theme.radius.control),
            color(palette.glow).gamma_multiply(0.6 * glow),
        ),
    );
}

/// Share of a setting row's width its control gets beside the name and explanation.
const CONTROL_SHARE: f32 = 0.42;

/** A setting row: name and explanation on the left, the control on the right.
A control too wide for its side, such as a long set of choices, goes on its
own line under the explanation instead of covering it; the row remembers how
wide its control was to decide. */
pub fn setting_row<'a, R>(
    ui: &mut Ui,
    look: &Look,
    title: impl Into<Words<'a>>,
    detail: impl Into<Words<'a>>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let (title, detail) = (title.into(), detail.into());
    ui.add_space(look.theme.spacing.tight);
    let background = ui.painter().add(Shape::Noop);
    let width_id = ui.scope_id().with(("setting-row-control", title.english()));
    let needed: f32 = ui.data(|data| data.get_temp(width_id)).unwrap_or(0.0);
    let control_width = ui.available_width() * CONTROL_SHARE;
    let words = |ui: &mut Ui| {
        ui.label(look.strong(title.shown()));
        if !detail.is_empty() {
            ui.label(
                egui::RichText::new(detail.shown())
                    .size(look.theme.type_scale.small + 0.5)
                    .color(look.ink_soft()),
            );
        }
    };
    let (row, used) = if needed > control_width {
        let row = ui.vertical(|ui| {
            words(ui);
            ui.add_space(look.theme.spacing.tight);
            ui.data_mut(|data| data.insert_temp(may_shrink_id(), true));
            let control = ui.horizontal(control);
            ui.data_mut(|data| data.remove::<bool>(may_shrink_id()));
            control
        });
        let used = row.inner.response.rect.width();
        (InnerResponse::new(row.inner.inner, row.response), used)
    } else {
        let row = ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - control_width);
                words(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
        });
        let used = row.inner.response.rect.width();
        (InnerResponse::new(row.inner.inner, row.response), used)
    };
    ui.data_mut(|data| data.insert_temp(width_id, used));
    let glow = settings_search::note(ui, &title, &detail, row.response.rect);
    found_glow(ui, look, background, row.response.rect, glow);
    row.inner
}

/// Something to know: a name with its explanation under it. Search finds it like a setting.
pub fn fact<'a>(
    ui: &mut Ui,
    look: &Look,
    title: impl Into<Words<'a>>,
    detail: impl Into<Words<'a>>,
) {
    let (title, detail) = (title.into(), detail.into());
    ui.add_space(look.theme.spacing.tight);
    let background = ui.painter().add(Shape::Noop);
    let row = ui.vertical(|ui| {
        ui.label(look.strong(title.shown()));
        ui.label(
            egui::RichText::new(detail.shown())
                .size(look.theme.type_scale.small + 0.5)
                .color(look.ink_soft()),
        );
    });
    let glow = settings_search::note(ui, &title, &detail, row.response.rect);
    found_glow(ui, look, background, row.response.rect, glow);
}

/** One of a few big choices: a card with an icon, a name and what it means,
ringed in the accent color while it is the one chosen. */
pub fn choice_card(
    ui: &mut Ui,
    look: &Look,
    icon_id: &str,
    title: &str,
    detail: &str,
    chosen: bool,
) -> Response {
    let drawn = card(ui, look, |ui| {
        ui.horizontal(|ui| {
            let side = look.theme.type_scale.display * 1.4;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
            let frame = IconFrame {
                rect,
                color: if chosen {
                    look.accent()
                } else {
                    look.ink_soft()
                },
                accent: look.accent(),
                hover: 0.0,
                press: 0.0,
                active: if chosen { 1.0 } else { 0.0 },
                time: look.clock(ui.ctx()),
            };
            icon::paint(ui.painter(), icon_id, &frame);
            ui.add_space(look.theme.spacing.normal);
            ui.vertical(|ui| {
                ui.label(look.heading(t(title), look.theme.type_scale.title));
                caption(ui, look, detail);
            });
        });
    });
    let rect = drawn.response.rect;
    let response = ui
        .interact(rect, ui.scope_id().with(("choice", title)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let ring = look.ease(
        ui.ctx(),
        response.id,
        chosen || response.hovered(),
        look.theme.motion.fast,
    );
    let strength = if chosen { ring } else { ring * 0.4 };
    ui.painter().rect_stroke(
        rect,
        radius(look.theme.radius.card),
        egui::Stroke::new(2.0, look.accent().gamma_multiply(strength)),
        egui::StrokeKind::Inside,
    );
    keep_alive(ui, look, response.hovered());
    response
}

/// Width of a usage meter's track, in points.
const METER_WIDTH: f32 = 120.0;
/// Height of a usage meter's track, in points.
const METER_HEIGHT: f32 = 8.0;

/** A sunken track filled to `share` (0 to 1): violet while fine, the warning
color when close and the danger color at the limit. An unknown share leaves
the track empty. The fill glides to a new share instead of jumping. */
pub fn meter(ui: &mut Ui, look: &Look, share: Option<f32>, tint: Rgba) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(METER_WIDTH, METER_HEIGHT), Sense::hover());
    let palette = &look.theme.palette;
    let corner = radius(METER_HEIGHT / 2.0);
    let painter = ui.painter();
    painter.rect_filled(rect, corner, color(palette.surface_sunken));
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, color(palette.outline)),
        StrokeKind::Inside,
    );
    let target = share.unwrap_or_default().clamp(0.0, 1.0);
    let shown = look.glide(
        ui.ctx(),
        response.id.with("fill"),
        target,
        look.theme.motion.normal,
    );
    if shown > 0.0 {
        // A sliver still shows as a rounded dot, so a little use is visible.
        let width = (rect.width() * shown).max(METER_HEIGHT);
        let fill = Rect::from_min_size(rect.min, Vec2::new(width, rect.height()));
        painter.rect_filled(fill, corner, color(tint));
    }
    response
}

/// A small glowing dot with a label, for statuses.
pub fn status_dot<'a>(ui: &mut Ui, tint: Color32, text: impl Into<Words<'a>>) -> Response {
    status_line(ui, tint, text.into().shown())
}

/// A small glowing dot beside text with a style of its own.
pub fn status_line(ui: &mut Ui, tint: Color32, text: impl Into<egui::WidgetText>) -> Response {
    ui.horizontal_top(|ui| {
        let line = ui.text_style_height(&egui::TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, line), Sense::hover());
        paint::glow(ui.painter(), rect.center(), 8.0, tint.gamma_multiply(0.5));
        ui.painter().circle_filled(rect.center(), 3.5, tint);
        // Long lines, such as a program's full path, wrap instead of running off the card.
        ui.add(egui::Label::new(text).wrap());
    })
    .response
}

/** A file or folder path with a copy button. A path too long for the row is
cut short with an ellipsis, and the whole path shows on hover. */
pub fn path_row(ui: &mut Ui, look: &Look, path: &str) {
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.add(egui::Label::new(
                egui::RichText::new(path).monospace().color(look.ink_soft()),
            ))
            .on_hover_text(path);
        },
        |ui| {
            if icon_button(ui, look, "copy", 28.0, Tone::Ghost, false)
                .on_hover_text(t("Copy path"))
                .clicked()
            {
                ui.ctx().copy_text(path.to_owned());
            }
        },
    );
}

/// Room beside the text for a scroll bar that stays in view.
const SCROLL_BAR_ROOM: f32 = 8.0;

/** Keeps a thin scroll bar beside whatever scrolls in `ui` from here on, so text
that goes on past the edge shows that it does before the pointer is over it. */
pub fn keep_scroll_bars(ui: &mut Ui) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.dormant_handle_opacity = scroll.active_handle_opacity;
    scroll.floating_allocated_width = SCROLL_BAR_ROOM;
}

/// How a scrolling list sits in its parent.
pub struct ScrollSpec<'a> {
    /// Keeps each list's scroll position apart.
    pub id_salt: &'a str,
    /// The list grows to this height before it scrolls.
    pub max_height: f32,
    /// Follows new content as it arrives, for streaming text.
    pub stick_to_bottom: bool,
}

/** A vertical scroll area that never cuts off the shadows inside it.

The content is inset by the room a raised control's shadow needs, and the
area itself reaches out by the same amount on the sides, so content lines up
where it would without the inset. Where content runs past the top or bottom,
it fades to clear instead of ending in a hard line, so whatever is behind the
list shows through. */
pub fn scroll<R>(
    ui: &mut Ui,
    look: &Look,
    spec: &ScrollSpec<'_>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let room = paint::controls_room(look);
    let side = f32::from(room.left);
    let outer = Rect::from_min_max(
        Pos2::new(ui.max_rect().left() - side, ui.cursor().top()),
        Pos2::new(ui.max_rect().right() + side, ui.max_rect().bottom()),
    );
    /* A child outside the parent's layout, so reaching into the padding does not
    widen the parent; the parent then advances past the rows the list used. */
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(outer)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let layer = child.layer_id();
    let mut painted = None;
    let output = ScrollArea::vertical()
        .id_salt(spec.id_salt)
        .max_height(spec.max_height + room.sum().y)
        .auto_shrink([false, true])
        .stick_to_bottom(spec.stick_to_bottom)
        .show(&mut child, |ui| {
            let from = edge_mask::next_shape(ui.ctx(), layer);
            let inner = egui::Frame::NONE
                .inner_margin(room)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add_contents(ui)
                })
                .inner;
            painted = Some((from, edge_mask::next_shape(ui.ctx(), layer)));
            inner
        });
    let used = child.min_rect();
    ui.advance_cursor_after_rect(Rect::from_min_max(
        Pos2::new(ui.max_rect().left(), used.top()),
        Pos2::new(ui.max_rect().right(), used.bottom()),
    ));
    let view = output.inner_rect;
    let offset = output.state.clamped_offset().y;
    let hidden_below = output.content_size.y - view.height() - offset;
    let fade = look.theme.spacing.scroll_fade.max(f32::from(room.bottom));
    /* The fade grows in with the distance scrolled, so a list resting at its top
    or bottom shows no fade at that end at all. */
    let mask = EdgeMask {
        view,
        fade,
        top: (offset / fade).clamp(0.0, 1.0),
        bottom: (hidden_below / fade).clamp(0.0, 1.0),
    };
    if let Some((from, to)) = painted {
        edge_mask::apply(ui.ctx(), layer, from, to, &mask);
    }
    output.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: f32 = 36.0;

    /// The height the prompt field asks for when it holds `text` and is `width` wide.
    fn wanted_height(text: &str, width: f32) -> f32 {
        let look = Look::built_in(dendri_core::Shade::Light);
        let ctx = egui::Context::default();
        let mut draft = text.to_owned();
        let mut wanted = 0.0;
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                let edit = egui::TextEdit::multiline(&mut draft);
                wanted = field_pill(ui, &look, LINE, LINE, edit).1;
            });
            // No renderer takes the font atlas here.
            output.textures_delta.clear();
        }
        wanted
    }

    #[test]
    fn an_empty_or_one_line_prompt_is_as_tall_as_the_buttons() {
        assert_eq!(wanted_height("", 400.0), LINE);
        assert_eq!(wanted_height("Open Notepad", 400.0), LINE);
    }

    #[test]
    fn the_prompt_text_sits_in_the_middle_of_the_pill() {
        let look = Look::built_in(dendri_core::Shade::Light);
        let ctx = egui::Context::default();
        look.apply(&ctx);
        let mut draft = String::new();
        let mut pill_middle = 0.0;
        let mut middle = None;
        // The first frame only loads fonts; the second draws the hint text.
        for _ in 0..2 {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(400.0);
                pill_middle = ui.cursor().top() + LINE / 2.0;
                let edit = egui::TextEdit::multiline(&mut draft).hint_text("Ask Dendri");
                field_pill(ui, &look, LINE, LINE, edit);
            });
            middle = drawn_text_middle(&ctx, output);
        }
        let middle = middle.expect("the hint text was drawn");
        assert!(
            (middle - pill_middle).abs() <= 1.5,
            "text middle {middle} vs pill middle {pill_middle}"
        );
    }

    /// The middle of the text drawn in the last frame, from the glyphs' own pixels.
    fn drawn_text_middle(ctx: &egui::Context, mut output: egui::FullOutput) -> Option<f32> {
        output.textures_delta.clear();
        let shapes = std::mem::take(&mut output.shapes);
        let mut ink = (f32::MAX, f32::MIN);
        for clipped in ctx.tessellate(shapes, output.pixels_per_point) {
            let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                continue;
            };
            for vertex in &mesh.vertices {
                if vertex.uv != egui::epaint::WHITE_UV {
                    ink = (ink.0.min(vertex.pos.y), ink.1.max(vertex.pos.y));
                }
            }
        }
        (ink.0 < ink.1).then_some((ink.0 + ink.1) / 2.0)
    }

    #[test]
    fn the_search_box_text_sits_in_the_middle() {
        let look = Look::built_in(dendri_core::Shade::Light);
        let ctx = egui::Context::default();
        look.apply(&ctx);
        let pill = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(212.0, 40.0));
        let mut query = String::new();
        let mut middle = None;
        // The first frame only loads fonts; the second draws the hint text.
        for _ in 0..2 {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                search_pill(
                    ui,
                    &look,
                    pill,
                    "test-search",
                    &mut query,
                    "Search settings",
                );
            });
            middle = drawn_text_middle(&ctx, output);
        }
        let middle = middle.expect("the hint text was drawn");
        assert!(
            (middle - pill.center().y).abs() <= 1.5,
            "text middle {middle} vs box middle {}",
            pill.center().y
        );
    }

    #[test]
    fn a_long_prompt_asks_for_more_room() {
        let long = "word ".repeat(200);
        assert!(wanted_height(&long, 400.0) > LINE * 2.0);
        assert!(wanted_height("one\ntwo\nthree", 400.0) > LINE);
    }
}
