/*!
    The activity feed beside the prompt bar. It shows only what matters: one
    short line for what Dendri is doing now, its answer, the question it asks
    before an action with yes and no under it, problems, and voice and driving
    notices. Every step and note stays in the log instead of piling up here.
*/

use dendri_agent::plans::Reminder;
use dendri_agent::ControlMode;
use dendri_core::{i18n::t, tr};
use dendri_desktop::when;
use egui::{
    Align, Color32, FontId, Id, Layout, Pos2, Rect, RichText, ScrollArea, Sense, TextureHandle,
    TextureOptions, Ui, Vec2,
};

use crate::agenda::Due;
use crate::alerts::AlertAnswer;
use crate::attachments;
use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::narrator::SpeechSettings;
use crate::prompt_bar::PromptAction;
use crate::state::{Conversation, FeedItem, Step, StepState, VoiceState};
use crate::widgets::{self, BubbleTint, Tone};

/// Bubbles leave this share of the bar's width free on the far side.
const BUBBLE_SHARE: f32 = 0.86;
/// Long replies and problems scroll inside their bubble past this height.
pub const WORDS_HEIGHT: f32 = 220.0;
/// Width of the live view of the screen.
const GLIMPSE_WIDTH: f32 = 220.0;
const LINE_ICON: f32 = 16.0;
/// Size of the button that takes back what was attached.
const REMOVE_SIZE: f32 = 20.0;
/// Attached files named one by one; the rest are counted.
const ATTACHED_SHOWN: usize = 4;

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
    /// Reminders ringing now.
    pub reminders: &'a [Reminder],
    /// Scheduled tasks waiting for a yes.
    pub tasks: &'a [Due],
    /// Something Dendri drew is on the screen, so it can be cleared here.
    pub drawings: bool,
    /// The feed is stacked above the row, so its last bubble is the nearest to it.
    pub above: bool,
}

/// What the feed keeps between frames.
#[derive(Default)]
pub struct FeedMemory {
    glimpse: Option<(u64, TextureHandle)>,
    /// The run whose answer was copied, so its button says so.
    copied: Option<u64>,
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
        // What the next request is about sits right beside the text field.
        if !view.above {
            feed.attachments(ui, actions);
        }
        feed.items(ui);
        self.copy_button(ui, &mut feed);
        // Dendri itself shows that it is thinking, so the feed draws no dots for it.
        if conversation.is_running() {
            // Words typed while Dendri works, so the user sees they reached it.
            if let Some(added) = conversation.added.last() {
                feed.note(ui, "added", &tr!("Added: {}", added.trim()));
            }
            if view.show_glimpse {
                self.live_view(ui, &mut feed);
            }
            if view.mode == ControlMode::Autonomous {
                feed.driving(ui);
            }
        }
        if let Some(problem) = view.setup_problem {
            feed.problem(ui, "setup", t(problem));
        }
        if let Some(error) = &conversation.error {
            feed.problem(ui, "error", t(error));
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
                &tr!("That worked twice. Save \"{}\" as a workflow to run it again with new details?", offer.shape()),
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
                t("Choose a model to start. Models live in Settings."),
            );
            // A lone pill takes the second place, so its click reads as false.
            if feed.pills(ui, None, ("Choose a model", "chip")) == Some(false) {
                actions.push(PromptAction::OpenModels);
            }
        }
        if let Some(approval) = &conversation.approval {
            feed.ask(ui, &approval.request.summary, actions);
        }
        feed.due(ui, actions);
        if view.drawings {
            // A lone pill takes the second place, so its click reads as false.
            if feed.pills(ui, None, ("Clear the drawings", "eraser")) == Some(false) {
                actions.push(PromptAction::ClearDrawings);
            }
        }
        if view.above {
            feed.attachments(ui, actions);
        }
    }

    /// Copies the answer about selected text, ready to paste back where the text came from.
    fn copy_button(&mut self, ui: &mut Ui, feed: &mut Feed<'_, '_>) {
        let conversation = feed.view.conversation;
        if !conversation.offers_copy || conversation.is_running() || conversation.error.is_some() {
            return;
        }
        let Some((_, text)) = latest_words(conversation) else {
            return;
        };
        let button = if self.copied == Some(conversation.run) {
            ("Copied", "tick", Tone::Raised)
        } else {
            ("Copy", "copy", Tone::Accent)
        };
        if feed.choices(ui, &[button]).is_some() {
            ui.ctx().copy_text(text.trim().to_owned());
            self.copied = Some(conversation.run);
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
        ui.add_space(look.theme.spacing.normal);
        let aspect = glimpse.height as f32 / glimpse.width.max(1) as f32;
        let size = Vec2::new(GLIMPSE_WIDTH, GLIMPSE_WIDTH * aspect);
        let appear = feed.appear(ui, ("look", 0));
        let width = feed.width;
        let bubble = widgets::bubble(ui, look, BubbleTint::Plain, appear, width, |ui| {
            icon_line(ui, look, "eye", look.accent(), 1.0, t("What Dendri sees"));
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
        widgets::bubble(ui, look, BubbleTint::Plain, appear, self.width, |ui| {
            words(ui, look, "said", text, look.ink(), true);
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
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, "driving");
        let text = tr!(
            "Dendri is driving. Move your mouse or press {} to take over.",
            self.view.stop_keys
        );
        let tint = color(look.theme.palette.driving);
        let bubble = widgets::bubble(ui, look, BubbleTint::Driving, appear, self.width, |ui| {
            icon_line(ui, look, "cursor", tint, 1.0, &text);
        });
        self.hits.push(bubble.response.rect);
    }

    /// What went wrong, scrolling inside the bubble when long, from its start.
    fn problem(&mut self, ui: &mut Ui, key: &str, text: &str) {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, key);
        let ink = color(look.theme.palette.danger);
        let width = self.width;
        let bubble = widgets::bubble(ui, look, BubbleTint::Problem, appear, width, |ui| {
            words(ui, look, key, text, ink, false);
        });
        self.hits.push(bubble.response.rect);
    }

    fn note(&mut self, ui: &mut Ui, key: &str, text: &str) {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, key);
        let bubble = widgets::bubble(ui, look, BubbleTint::Plain, appear, self.width, |ui| {
            widgets::caption(ui, look, text.to_owned());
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
                    t("Listening. Pause when you're done.").to_owned()
                } else {
                    tr!(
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
                        t("Making out what you said."),
                    );
                });
                self.hits.push(bubble.response.rect);
            }
            VoiceState::Problem(problem) => {
                self.problem(ui, "voice", t(&problem.message()));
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
                egui::Label::new(look.strong(question))
                    .wrap()
                    .halign(Align::LEFT),
            );
        });
        self.hits.push(bubble.response.rect);
        if let Some(allowed) = self.pills(ui, Some(("Yes", "tick")), ("No", "close")) {
            actions.push(PromptAction::Answer(allowed));
        }
    }

    /// What goes with the next request, and one-click requests that fit it.
    fn attachments(&mut self, ui: &mut Ui, actions: &mut Vec<PromptAction>) {
        let attached = &self.view.conversation.attachments;
        if attached.is_empty() {
            return;
        }
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, ("attached", attached.len()));
        let bubble = widgets::bubble(ui, look, BubbleTint::Ask, appear, self.width, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = look.theme.spacing.tight;
                let remove =
                    widgets::icon_button(ui, look, "close", REMOVE_SIZE, Tone::Ghost, false)
                        .on_hover_text(t("Remove"))
                        .clicked();
                ui.vertical(|ui| {
                    for attachment in attached.iter().take(ATTACHED_SHOWN) {
                        let label = attachment.label();
                        icon_line(ui, look, attachment.icon(), look.accent(), 0.0, &label);
                    }
                    if attached.len() > ATTACHED_SHOWN {
                        let more = attached.len() - ATTACHED_SHOWN;
                        widgets::caption(ui, look, tr!("and {} more", more));
                    }
                });
                remove
            })
            .inner
        });
        self.hits.push(bubble.response.rect);
        if bubble.inner {
            actions.push(PromptAction::Detach);
        }
        let suggestions = attachments::suggestions(attached);
        let buttons: Vec<(&str, &str, Tone)> = suggestions
            .iter()
            .map(|suggestion| (suggestion.label, suggestion.icon, Tone::Raised))
            .collect();
        if let Some(chosen) = self.choices(ui, &buttons) {
            actions.push(PromptAction::Suggested(&suggestions[chosen]));
        }
    }

    /// Reminders that ring and scheduled tasks whose time has come.
    fn due(&mut self, ui: &mut Ui, actions: &mut Vec<PromptAction>) {
        let today = when::today();
        for reminder in self.view.reminders {
            let title = tr!("Reminder, {}", when::moment(reminder.next, today));
            let answer = self.question(
                ui,
                ("reminder", reminder.id),
                (&title, "bell", &reminder.text),
                [("Done", "tick"), ("In 10 minutes", "clock")],
            );
            if let Some(done) = answer {
                actions.push(PromptAction::Answered(if done {
                    AlertAnswer::ReminderDone(reminder.id)
                } else {
                    AlertAnswer::ReminderLater(reminder.id)
                }));
            }
        }
        for task in self.view.tasks {
            let title = tr!("Time for this, {}", when::moment(task.at, today));
            let answer = self.question(
                ui,
                ("task", task.id),
                (&title, "clock", &task.task),
                [("Start", "send"), ("Not now", "close")],
            );
            if let Some(start) = answer {
                actions.push(PromptAction::Answered(if start {
                    AlertAnswer::StartTask(task.id)
                } else {
                    AlertAnswer::SkipTask(task.id)
                }));
            }
        }
    }

    /// A small title over what it is about, with two answers under it.
    fn question(
        &mut self,
        ui: &mut Ui,
        key: (&str, u64),
        (title, icon_id, text): (&str, &str, &str),
        [yes, no]: [(&str, &str); 2],
    ) -> Option<bool> {
        let look = self.view.look;
        ui.add_space(look.theme.spacing.normal);
        let appear = self.appear(ui, key);
        let bubble = widgets::bubble(ui, look, BubbleTint::Ask, appear, self.width, |ui| {
            icon_line(ui, look, icon_id, look.accent(), 1.0, title);
            ui.add(
                egui::Label::new(look.strong(text))
                    .wrap()
                    .halign(Align::LEFT),
            );
        });
        self.hits.push(bubble.response.rect);
        self.pills(ui, Some(yes), no)
    }

    /** Two small pills under a bubble, the first in the accent tone, read from
    Dendri outward. Returns true for the first, false for the second. */
    fn pills(
        &mut self,
        ui: &mut Ui,
        first: Option<(&str, &str)>,
        second: (&str, &str),
    ) -> Option<bool> {
        let mut buttons = Vec::with_capacity(2);
        if let Some((label, icon_id)) = first {
            buttons.push((label, icon_id, Tone::Accent));
        }
        buttons.push((second.0, second.1, Tone::Raised));
        let last = buttons.len() - 1;
        self.choices(ui, &buttons).map(|chosen| chosen != last)
    }

    /** Pills under a bubble, on Dendri's side, read left to right, in as many
    rows as they need. Returns the one clicked. */
    fn choices(&mut self, ui: &mut Ui, buttons: &[(&str, &str, Tone)]) -> Option<usize> {
        let look = self.view.look;
        let gap = ui.spacing().item_spacing.x;
        let widths: Vec<f32> = buttons
            .iter()
            .map(|(label, icon_id, _)| widgets::pill_size(ui, look, t(label), Some(icon_id)).x)
            .collect();
        let right = ui.layout().horizontal_align() == Align::Max;
        let mut answer = None;
        for row in rows(&widths, gap, ui.available_width()) {
            ui.add_space(look.theme.spacing.tight);
            // Facing right, the row fills from the right, so the last one goes first.
            let (direction, order): (Layout, Vec<usize>) = if right {
                (Layout::right_to_left(Align::Center), row.rev().collect())
            } else {
                (Layout::left_to_right(Align::Center), row.collect())
            };
            let size = Vec2::new(ui.available_width(), 0.0);
            ui.allocate_ui_with_layout(size, direction, |ui| {
                for index in order {
                    let (label, icon_id, tone) = buttons[index];
                    let pill = widgets::pill_button(ui, look, label, Some(icon_id), tone);
                    self.hits.push(pill.rect);
                    if pill.clicked() {
                        answer = Some(index);
                    }
                }
            });
        }
        answer
    }
}

/// Splits things `widths` wide into rows no wider than `room`, each with at least one.
fn rows(widths: &[f32], gap: f32, room: f32) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    for (index, width) in widths.iter().enumerate() {
        if index > start && used + gap + width > room {
            rows.push(start..index);
            start = index;
            used = 0.0;
        }
        used += if index > start { gap + width } else { *width };
    }
    if start < widths.len() {
        rows.push(start..widths.len());
    }
    rows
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

/** Selectable text that scrolls inside its bubble once it is long. `growing`
text keeps its newest end in view; other text starts at its first line. */
fn words(ui: &mut Ui, look: &Look, key: &str, text: &str, ink: Color32, growing: bool) {
    let text = text.trim();
    let label = egui::Label::new(RichText::new(text).color(ink))
        .selectable(true)
        .wrap()
        .halign(Align::LEFT);
    let font = FontId::proportional(look.theme.type_scale.body);
    let height = ui
        .painter()
        .layout(text.to_owned(), font, ink, ui.available_width())
        .size()
        .y;
    if height <= WORDS_HEIGHT {
        ui.add(label);
        return;
    }
    /* A feed above the row is as tall as its bubbles were last frame, so a bubble
    that took only the height it was given would stay a few lines tall. */
    ScrollArea::vertical()
        .id_salt(("dendri-words", key))
        .max_height(WORDS_HEIGHT)
        .min_scrolled_height(WORDS_HEIGHT)
        .stick_to_bottom(growing)
        .show(ui, |ui| ui.add(label));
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
    use crate::attachments::Attachment;
    use crate::page_stage::{self, Stage};
    use chrono::NaiveDate;
    use dendri_agent::plans::Timing;
    use dendri_core::Shade;
    use dendri_desktop::selection::Selection;

    /// A finished answer about selected text, files waiting, a reminder and a scheduled task.
    fn busy_day() -> (Conversation, Vec<Reminder>, Vec<Due>) {
        let at = NaiveDate::from_ymd_opt(2027, 1, 4)
            .and_then(|date| date.and_hms_opt(15, 0, 0))
            .expect("a real time");
        let conversation = Conversation {
            attachments: vec![Attachment::Selected(Selection {
                text: "The quarterly numbers came in later than planned, which moved the whole review to the week after next.".into(),
                program: "chrome".into(),
            })],
            feed: vec![FeedItem::Said("The review moved because the numbers were late.".into())],
            offers_copy: true,
            ..Conversation::default()
        };
        let reminder = Reminder {
            id: 1,
            text: "Call Mom".into(),
            timing: Timing::once(at),
            next: at,
        };
        let task = Due::asked(2, "Sort my Downloads folder by type", at);
        (conversation, vec![reminder], vec![task])
    }

    fn draw(
        ui: &mut Ui,
        look: &Look,
        (conversation, reminders, tasks): &(Conversation, Vec<Reminder>, Vec<Due>),
    ) -> Vec<Rect> {
        let mut hits = Vec::new();
        let view = FeedView {
            look,
            conversation,
            mode: ControlMode::Ask,
            stop_keys: "Esc twice",
            voice_hotkey: "Ctrl+Alt+V",
            show_glimpse: false,
            needs_model: false,
            setup_problem: None,
            speech: &SpeechSettings::default(),
            reminders,
            tasks,
            drawings: true,
            above: false,
        };
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            FeedMemory::default().show(ui, &view, &mut hits, &mut Vec::new());
        });
        hits
    }

    /// The feed's share of the narrowest prompt bar.
    const SIZE: Vec2 = Vec2::new(420.0, 560.0);

    #[test]
    fn everything_in_a_full_feed_stays_inside_the_bar() {
        let day = busy_day();
        for language in dendri_core::i18n::languages() {
            let mut stage = Stage::new("feed-fits", Shade::Light);
            dendri_core::i18n::in_language(language.code, || {
                stage.run(SIZE, |ui, page| {
                    let hits = draw(ui, page.look, &day);
                    assert!(hits.len() > 8, "bubbles and their buttons");
                    for hit in hits {
                        assert!(
                            hit.left() >= -0.5 && hit.right() <= SIZE.x + 0.5,
                            "{hit:?} in {}",
                            language.code
                        );
                    }
                });
            });
        }
    }

    #[test]
    fn everything_in_a_full_feed_is_translated() {
        let day = busy_day();
        for language in dendri_core::i18n::languages().iter().skip(1) {
            let mut stage = Stage::new("feed-words", Shade::Light);
            let missing = dendri_core::i18n::missing_in(language.code, || {
                stage.run(SIZE, |ui, page| {
                    draw(ui, page.look, &day);
                });
            });
            assert!(
                missing.is_empty(),
                "{} has no words for: {missing:#?}",
                language.code
            );
        }
    }

    #[test]
    #[ignore = "writes pictures for a person to check"]
    fn draw_a_full_feed_for_a_look() {
        let Some(out) = page_stage::picture_folder() else {
            return;
        };
        if !page_stage::wanted("feed") {
            return;
        }
        let day = busy_day();
        for (shade, language) in [
            (Shade::Light, "en"),
            (Shade::Dark, "en"),
            (Shade::Light, "fil"),
        ] {
            let mut stage = Stage::new("feed-look", shade);
            let picture = dendri_core::i18n::in_language(language, || {
                stage.picture(SIZE, 1.5, |ui, page| {
                    draw(ui, page.look, &day);
                })
            });
            picture
                .save(out.join(format!("feed-{shade:?}-{language}.png")))
                .expect("the picture is written");
        }
    }

    #[test]
    fn rows_hold_what_fits_and_never_nothing() {
        assert!(rows(&[], 4.0, 100.0).is_empty());
        assert_eq!(rows(&[40.0, 40.0, 40.0], 4.0, 100.0), vec![0..2, 2..3]);
        assert_eq!(rows(&[300.0, 40.0], 4.0, 100.0), vec![0..1, 1..2]);
        assert_eq!(rows(&[48.0, 48.0], 4.0, 100.0), vec![0..2]);
    }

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
