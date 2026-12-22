/*!
    The activity feed beside the prompt bar. It shows only what matters: one
    short line for what Dendri is doing now, its answer, the question it asks
    before an action with yes and no under it, problems, and voice and driving
    notices. Every step and note stays in the log instead of piling up here.
*/

use dendri_agent::ControlMode;
use egui::{
    Align, Color32, FontId, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, TextureHandle,
    TextureOptions, Ui, Vec2,
};

use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::narrator::SpeechSettings;
use crate::prompt_bar::PromptAction;
use crate::state::{Conversation, FeedItem, Step, StepState, VoiceState};
use crate::widgets::{self, BubbleTint, Tone};

/// Bubbles leave this share of the bar's width free on the far side.
const BUBBLE_SHARE: f32 = 0.86;
/// Long replies scroll inside their bubble past this height.
const SAID_HEIGHT: f32 = 220.0;
/// Width of the live view of the screen.
const GLIMPSE_WIDTH: f32 = 220.0;
const LINE_ICON: f32 = 16.0;

/// What the feed shows this frame.
pub struct FeedView<'a> {
    pub look: &'a Look,
    pub conversation: &'a Conversation,
    pub mode: ControlMode,
    /// How to stop Dendri, as the user would press it.
    pub stop_keys: &'a str,
    pub voice_hotkey: &'a str,
    /// Shows the last picture of the screen while Dendri works.
    pub show_glimpse: bool,
    /// No model is chosen yet, so the feed says how to pick one.
    pub needs_model: bool,
    /// A setup problem that stops runs from working, such as a missing helper program.
    pub setup_problem: Option<&'a str>,
    /// Decides which answers are only spoken, so their bubble stays hidden.
    pub speech: &'a SpeechSettings,
}

/// What the feed keeps between frames: the uploaded picture of the screen.
#[derive(Default)]
pub struct FeedMemory {
    glimpse: Option<(u64, TextureHandle)>,
}

impl FeedMemory {
    /// Draws every bubble that has something to say, adding their rects to `hits`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &FeedView<'_>,
        hits: &mut Vec<Rect>,
        actions: &mut Vec<PromptAction>,
    ) {
        let mut feed = Feed {
            view,
            hits,
            width: ui.available_width() * BUBBLE_SHARE,
        };
        let conversation = view.conversation;
        feed.items(ui);
        // Dendri itself shows that it is thinking, so the feed draws no dots for it.
        if conversation.is_running() {
            // Words typed while Dendri works, so the user sees they reached it.
            if let Some(added) = conversation.added.last() {
                feed.note(ui, "added", &format!("Added: {}", added.trim()));
            }
            if view.show_glimpse {
                self.live_view(ui, &mut feed);
            }
            if view.mode == ControlMode::Autonomous {
                feed.driving(ui);
            }
        }
        if let Some(problem) = view.setup_problem {
            feed.problem(ui, "setup", problem);
        }
        if let Some(error) = &conversation.error {
            feed.problem(ui, "error", error);
        }
        match &conversation.usage_notice {
            Some((warning, true)) => feed.problem(ui, "usage", warning),
            Some((warning, false)) => feed.note(ui, "usage", warning),
            None => {}
        }
        feed.voice(ui, actions);
        if let Some(offer) = conversation
            .workflow_offer
            .as_ref()
            .filter(|_| !conversation.is_running())
        {
            feed.note(
                ui,
                "workflow",
                &format!(
                    "That worked twice. Save \"{}\" as a workflow to run it again with new details?",
                    offer.shape()
                ),
            );
            let answer = feed.pills(ui, Some(("Save workflow", "plus")), ("No thanks", "close"));
            if let Some(keep) = answer {
                actions.push(PromptAction::KeepWorkflow(keep));
            }
        }
        if view.needs_model && !conversation.is_running() {
            feed.note(
                ui,
                "hint",
                "Choose a model to start. Models live in Settings.",
            );
            // A lone pill takes the second place, so its click reads as false.
            if feed.pills(ui, None, ("Choose a model", "chip")) == Some(false) {
                actions.push(PromptAction::OpenModels);
            }
        }
        if let Some(approval) = &conversation.approval {
            feed.ask(ui, &approval.request.summary, actions);
        }
    }

    /// The last thing Dendri looked at, so the user sees what it sees.
    fn live_view(&mut self, ui: &mut Ui, feed: &mut Feed<'_, '_>) {
        let conversation = feed.view.conversation;
        let Some(glimpse) = &conversation.glimpse else {
            return;
        };
        let version = conversation.glimpse_version;
        if self
            .glimpse
            .as_ref()
            .is_none_or(|(seen, _)| *seen != version)
        {
            let size = [glimpse.width as usize, glimpse.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &glimpse.rgba);
            let texture = ui
                .ctx()
                .load_texture("dendri-glimpse", image, TextureOptions::LINEAR);
            self.glimpse = Some((version, texture));
        }
        let Some((_, texture)) = &self.glimpse else {
            return;
        };
        let look = feed.view.look;
        let aspect = glimpse.height as f32 / glimpse.width.max(1) as f32;
        let size = Vec2::new(GLIMPSE_WIDTH, GLIMPSE_WIDTH * aspect);
        let appear = feed.appear(ui, ("look", 0));
        let width = feed.width;
        let bubble = widgets::bubble(ui, look, BubbleTint::Plain, appear, width, |ui| {
            icon_line(ui, look, "eye", look.accent(), 1.0, "What Dendri sees");
            ui.add_space(look.theme.spacing.tight);
            ui.add(
                egui::Image::from_texture((texture.id(), size))
                    .fit_to_exact_size(size)
                    .corner_radius(radius(look.theme.radius.control)),
            );
        });
        feed.hits.push(bubble.response.rect);
    }
}

/// One frame's drawing of the feed.
struct Feed<'v, 'h> {
    view: &'v FeedView<'v>,
    hits: &'h mut Vec<Rect>,
    width: f32,
}

impl Feed<'_, '_> {
    /// How far a bubble has arrived; each run's bubbles animate in fresh.
    fn appear(&self, ui: &Ui, key: impl std::hash::Hash + std::fmt::Debug) -> f32 {
        let id = Id::unique(("dendri-feed", self.view.conversation.run, key));
        let look = self.view.look;
        look.arrival(ui.ctx(), id, look.theme.motion.normal)
    }

    /** What Dendri is doing now, while it works, and its latest words. Earlier
    steps and words stay in the log, so the feed never grows into a list. */
    fn items(&mut self, ui: &mut Ui) {
        let look = self.view.look;
        let conversation = self.view.conversation;
        let current = conversation
            .is_running()
            .then(|| conversation.steps().next_back())
            .flatten();
        let latest = latest_words(conversation).filter(|(_, text)| !self.view.speech.hides(text));
        if current.is_none() && latest.is_none() {
            return;
        }
        ui.add_space(look.theme.spacing.normal);
        if let Some(step) = current {
            let appear = self.appear(ui, "status");
            let rect = self.step(ui, step, appear);
            self.hits.push(rect);
        }
        if let Some((index, text)) = latest {
            let appear = self.appear(ui, ("said", index));
            let rect = self.said(ui, text, appear);
            self.hits.push(rect);
        }
    }

    /// What Dendri said, selectable, scrolling inside the bubble when long.
    fn said(&mut self, ui: &mut Ui, text: &str, appear: f32) -> Rect {
        let look = self.view.look;
        let text = text.trim();
        let rich = RichText::new(text).color(look.ink());
        widgets::bubble(ui, look, BubbleTint::Plain, appear, self.width, |ui| {
            let label = egui::Label::new(rich)
                .selectable(true)
                .wrap()
                .halign(Align::LEFT);
            let wrap = ui.available_width();
            let font = FontId::proportional(look.theme.type_scale.body);
            let height = ui
                .painter()
                .layout(text.to_owned(), font, look.ink(), wrap)
                .size()
                .y;
            if height <= SAID_HEIGHT {
                ui.add(label);
            } else {
                ScrollArea::vertical()
                    .id_salt("dendri-said")
                    .max_height(SAID_HEIGHT)
                    .stick_to_bottom(true)
                    .show(ui, |ui| ui.add(label));
            }
        })
        .response
        .rect
    }

    /// One action: its state icon and Dendri's words for it.
    fn step(&mut self, ui: &mut Ui, step: &Step, appear: f32) -> Rect {
        let look = self.view.look;
        let palette = &look.theme.palette;
        let (icon_id, tint, active) = match &step.state {
            StepState::Running => ("refresh", look.accent(), 1.0),
            StepState::Done => ("check", color(palette.success), 1.0),
            StepState::Failed(_) => ("close", color(palette.danger), 0.0),
        };
        let bubble = widgets::bubble(ui, look, BubbleTint::Plain, appear, self.width, |ui| {
            icon_line(ui, look, icon_id, tint, active, step.label())
        });
        let line = bubble.inner;
        if let StepState::Failed(detail) = &step.state {
            line.on_hover_text(detail);
        }
        if step.state == StepState::Running && !look.reduce_motion {
            ui.ctx().request_repaint();
        }
        bubble.response.rect
    }

    /// A notice while Dendri moves the mouse and keyboard without asking.
    fn driving(&mut self, ui: &mut Ui) {
        let look = self.view.look;
        let appear = self.appear(ui, "driving");
        let text = format!(
            "Dendri is driving. Move your mouse or press {} to take over.",
            self.view.stop_keys
        );
        let tint = color(look.theme.palette.driving);
        let bubble = widgets::bubble(ui, look, BubbleTint::Driving, appear, self.width, |ui| {
            icon_line(ui, look, "cursor", tint, 1.0, &text);
        });
        self.hits.push(bubble.response.rect);
    }

    fn problem(&mut self, ui: &mut Ui, key: &str, text: &str) {
        let look = self.view.look;
        let appear = self.appear(ui, key);
        let ink = color(look.theme.palette.danger);
        let width = self.width;
        let bubble = widgets::bubble(ui, look, BubbleTint::Problem, appear, width, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).color(ink))
                    .wrap()
                    .halign(Align::LEFT),
            );
        });
        self.hits.push(bubble.response.rect);
    }

    fn note(&mut self, ui: &mut Ui, key: &str, text: &str) {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, key);
        let bubble = widgets::bubble(ui, look, BubbleTint::Plain, appear, self.width, |ui| {
            widgets::caption(ui, look, text);
        });
        self.hits.push(bubble.response.rect);
    }

    /// Listening, or the one fix voice needs, with a button that opens it.
    fn voice(&mut self, ui: &mut Ui, actions: &mut Vec<PromptAction>) {
        let look = self.view.look;
        match &self.view.conversation.voice {
            VoiceState::Off | VoiceState::Waiting => {}
            // Listening only for a stop while Dendri works needs no bubble until the user talks.
            VoiceState::Listening { .. }
                if self.view.conversation.overhearing && !self.view.conversation.talking => {}
            VoiceState::Listening { hands_free } => {
                ui.add_space(look.theme.spacing.normal);
                let appear = self.appear(ui, "listening");
                let text = if *hands_free {
                    "Listening. Pause when you're done.".to_owned()
                } else {
                    format!(
                        "Listening. Let go of {} or click the mic to send.",
                        self.view.voice_hotkey
                    )
                };
                let heard = live_words(&self.view.conversation.draft);
                let bubble = widgets::bubble(ui, look, BubbleTint::Ask, appear, self.width, |ui| {
                    icon_line(ui, look, "mic", look.accent(), 1.0, &text);
                    // What Dendri makes out so far, so the user sees it hear them as they talk.
                    if let Some(heard) = &heard {
                        ui.add(
                            egui::Label::new(RichText::new(heard).color(look.ink()))
                                .wrap()
                                .halign(Align::LEFT),
                        );
                    }
                });
                self.hits.push(bubble.response.rect);
            }
            VoiceState::Understanding { .. } => {
                ui.add_space(look.theme.spacing.normal);
                let appear = self.appear(ui, "understanding");
                let bubble = widgets::bubble(ui, look, BubbleTint::Ask, appear, self.width, |ui| {
                    icon_line(
                        ui,
                        look,
                        "mic",
                        look.accent(),
                        1.0,
                        "Making out what you said.",
                    );
                });
                self.hits.push(bubble.response.rect);
            }
            VoiceState::Problem(problem) => {
                ui.add_space(look.theme.spacing.normal);
                self.problem(ui, "voice", &problem.message());
                let fix = problem.settings_page();
                let answer = self.pills(
                    ui,
                    fix.map(|_| ("Open settings", "sliders")),
                    ("Dismiss", "close"),
                );
                match answer {
                    Some(true) => {
                        if let Some(page) = fix {
                            actions.push(PromptAction::FixVoice(page));
                        }
                    }
                    Some(false) => actions.push(PromptAction::DismissVoice),
                    None => {}
                }
            }
        }
    }

    /// The question before an action, with yes and no under it.
    fn ask(&mut self, ui: &mut Ui, summary: &str, actions: &mut Vec<PromptAction>) {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, ("ask", summary));
        let question = format!("{}?", summary.trim_end_matches(['.', '?']));
        let bubble = widgets::bubble(ui, look, BubbleTint::Ask, appear, self.width, |ui| {
            widgets::caption(ui, look, "Dendri wants to");
            ui.add(
                egui::Label::new(RichText::new(question).color(look.ink()).strong())
                    .wrap()
                    .halign(Align::LEFT),
            );
        });
        self.hits.push(bubble.response.rect);
        if let Some(allowed) = self.pills(ui, Some(("Yes", "check")), ("No", "close")) {
            actions.push(PromptAction::Answer(allowed));
        }
    }

    /** Two small pills under a bubble, the first in the accent tone, read from
    Dendri outward. Returns true for the first, false for the second. */
    fn pills(
        &mut self,
        ui: &mut Ui,
        first: Option<(&str, &str)>,
        second: (&str, &str),
    ) -> Option<bool> {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.tight);
        let right = ui.layout().horizontal_align() == Align::Max;
        let direction = if right {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        let mut answer = None;
        let size = Vec2::new(ui.available_width(), 0.0);
        ui.allocate_ui_with_layout(size, direction, |ui| {
            /* Facing right, the row fills from the right, so the second pill goes
            first to keep the first pill on the left as it reads. */
            let mut add = |ui: &mut Ui, which: bool| {
                let (label, icon_id, tone) = match (which, first) {
                    (true, Some((label, icon_id))) => (label, icon_id, Tone::Accent),
                    (true, None) => return,
                    (false, _) => (second.0, second.1, Tone::Raised),
                };
                let pill = widgets::pill_button(ui, look, label, Some(icon_id), tone);
                self.hits.push(pill.rect);
                if pill.clicked() {
                    answer = Some(which);
                }
            };
            let order = if right { [false, true] } else { [true, false] };
            for which in order {
                add(ui, which);
            }
        });
        answer
    }
}

/// Dendri's newest words in this run and where they sit in the feed, if it said anything.
fn latest_words(conversation: &Conversation) -> Option<(usize, &str)> {
    conversation
        .feed
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, item)| match item {
            FeedItem::Said(text) if !text.trim().is_empty() => Some((index, text.as_str())),
            _ => None,
        })
}

/** An icon and a line of text side by side, sized to the text so the bubble
hugs it. The text wraps at the width left. */
fn icon_line(
    ui: &mut Ui,
    look: &Look,
    icon_id: &str,
    tint: Color32,
    active: f32,
    text: &str,
) -> egui::Response {
    let gap = look.theme.spacing.tight + 2.0;
    let wrap = (ui.available_width() - LINE_ICON - gap).max(LINE_ICON);
    let font = FontId::proportional(look.theme.type_scale.small + 1.0);
    let galley = ui.painter().layout(text.to_owned(), font, look.ink(), wrap);
    let height = galley.size().y.max(LINE_ICON);
    let size = Vec2::new(LINE_ICON + gap + galley.size().x, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.top() + (height - LINE_ICON) / 2.0),
        Vec2::splat(LINE_ICON),
    );
    let frame = IconFrame {
        rect: icon_rect,
        color: tint,
        accent: tint,
        hover: 0.0,
        press: 0.0,
        active,
        time: look.clock(ui.ctx()),
    };
    icon::paint(ui.painter(), icon_id, &frame);
    let text_top = rect.top() + (height - galley.size().y) / 2.0;
    let text_pos = Pos2::new(icon_rect.right() + gap, text_top);
    ui.painter().galley(text_pos, galley, look.ink());
    response
}

/// Most characters of live words shown while listening; the start gives way to the newest.
const LIVE_WORDS_SHOWN: usize = 220;

/// The words heard so far, their newest part when they run long.
fn live_words(draft: &str) -> Option<String> {
    let words = draft.trim();
    if words.is_empty() {
        return None;
    }
    let count = words.chars().count();
    if count <= LIVE_WORDS_SHOWN {
        return Some(words.to_owned());
    }
    let tail: String = words.chars().skip(count - LIVE_WORDS_SHOWN).collect();
    Some(format!("\u{2026}{}", tail.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_words_show_whole_until_they_run_long() {
        assert_eq!(live_words("  "), None);
        assert_eq!(live_words(" open notepad "), Some("open notepad".into()));
        let long = "word ".repeat(100);
        let shown = live_words(&long).expect("words");
        assert!(shown.starts_with('\u{2026}'));
        assert!(shown.chars().count() <= LIVE_WORDS_SHOWN + 1);
    }
}
