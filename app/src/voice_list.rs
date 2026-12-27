/*!
    The voices to choose from in Settings, Voice: each on a tile of its own
    under a heading, with a word on how it sounds and a button to hear it before
    choosing it.
*/

use dendri_core::i18n::t;
use dendri_desktop::speaker::VoiceInfo;
use egui::{CursorIcon, RichText, Sense, StrokeKind, Ui, Vec2};

use crate::look::{color, radius, Look};
use crate::widgets::{self, Tone};

/// The narrowest a tile gets before there are fewer beside each other.
const TILE_WIDTH: f32 = 170.0;
const TILE_HEIGHT: f32 = 46.0;
const MOST_COLUMNS: usize = 3;
/// Height of a line of text, as a share of its size.
const LINE_HEIGHT: f32 = 1.25;
const PLAY_BUTTON: f32 = 28.0;

/// What the user did in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// Chose the voice with this id.
    Chosen(String),
    /// Wants to hear the voice with this id.
    Heard(String),
}

/// The voices under one heading.
struct Group<'a> {
    name: &'a str,
    voices: Vec<&'a VoiceInfo>,
}

/// Draws `voices` with the one whose id is `chosen` marked, and returns what the user did.
pub fn show(ui: &mut Ui, look: &Look, voices: &[VoiceInfo], chosen: &str) -> Option<Picked> {
    let mut picked = None;
    let gap = look.theme.spacing.normal;
    for group in grouped(voices) {
        ui.add_space(gap);
        ui.label(RichText::new(t(group.name)).color(look.ink()).strong());
        ui.add_space(look.theme.spacing.tight);
        let width = ui.available_width();
        let columns = (((width + gap) / (TILE_WIDTH + gap)) as usize).clamp(1, MOST_COLUMNS);
        let size = Vec2::new(
            (width - gap * (columns - 1) as f32) / columns as f32,
            TILE_HEIGHT,
        );
        for row in group.voices.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for voice in row {
                    let found = tile(ui, look, voice, size, voice.id == chosen);
                    picked = found.or(picked.take());
                }
            });
            ui.add_space(look.theme.spacing.tight);
        }
    }
    picked
}

/// The voices by heading, both in the order they are listed.
fn grouped(voices: &[VoiceInfo]) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    for voice in voices {
        match groups.iter_mut().find(|group| group.name == voice.group) {
            Some(group) => group.voices.push(voice),
            None => groups.push(Group {
                name: &voice.group,
                voices: vec![voice],
            }),
        }
    }
    groups
}

/// One voice: its name, how it sounds, and the button that plays it.
fn tile(ui: &mut Ui, look: &Look, voice: &VoiceInfo, size: Vec2, chosen: bool) -> Option<Picked> {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.scope_id().with(("voice", &voice.id));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let warmth = look.ease(
        ui.ctx(),
        id,
        chosen || response.hovered(),
        look.theme.motion.fast,
    );
    let corner = radius(look.theme.radius.control);
    let painter = ui.painter();
    painter.rect_filled(rect, corner, color(look.theme.palette.surface_sunken));
    let ring = look
        .accent()
        .gamma_multiply(if chosen { warmth } else { warmth * 0.4 });
    painter.rect_stroke(
        rect,
        corner,
        egui::Stroke::new(1.5, ring),
        StrokeKind::Inside,
    );
    let inside = rect.shrink2(Vec2::new(look.theme.spacing.normal, 4.0));
    let mut heard = false;
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(inside).layout(layout));
    heard |= widgets::icon_button(&mut inner, look, "play", PLAY_BUTTON, Tone::Ghost, false)
        .on_hover_text(t("Hear it"))
        .clicked();
    inner.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let scale = &look.theme.type_scale;
        let text = (scale.body + scale.small) * LINE_HEIGHT;
        ui.add_space(((ui.available_height() - text) / 2.0).max(0.0));
        let name = RichText::new(&voice.name).color(look.ink()).strong();
        ui.add(egui::Label::new(name).truncate().selectable(false));
        // What a Windows voice has here is its language's code, the same in every language.
        let about = if voice.built_in() {
            t(&voice.about)
        } else {
            &voice.about
        };
        let about = RichText::new(about)
            .color(look.ink_soft())
            .size(look.theme.type_scale.small);
        ui.add(egui::Label::new(about).truncate().selectable(false));
    });
    if heard {
        return Some(Picked::Heard(voice.id.clone()));
    }
    (response.clicked() && !chosen).then(|| Picked::Chosen(voice.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(id: &str, group: &str) -> VoiceInfo {
        VoiceInfo {
            id: id.into(),
            name: id.into(),
            group: group.into(),
            about: "Deep".into(),
        }
    }

    #[test]
    fn voices_stay_in_order_under_their_heading() {
        let voices = [voice("a", "One"), voice("b", "Two"), voice("c", "One")];
        let groups = grouped(&voices);
        let names: Vec<&str> = groups.iter().map(|group| group.name).collect();
        assert_eq!(names, ["One", "Two"]);
        let first: Vec<&str> = groups[0].voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(first, ["a", "c"]);
        assert!(grouped(&[]).is_empty());
    }
}
