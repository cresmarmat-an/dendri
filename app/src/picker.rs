use dendri_agent::{AgentSettings, ModelInfo, ProviderStatus};
use egui::{CursorIcon, Pos2, Rect, RichText, Sense, Ui, Vec2};

use crate::events::ListingStep;
use crate::icon::{self, IconFrame};
use crate::look::{color, radius, Look};
use crate::state::{Listing, ModelCatalog, Models, ProviderEntry};
use crate::widgets::{self, Tone};

// Lines under a provider's name start past its status dot.
const INDENT: f32 = 18.0;
/// How often the seconds beside a model list being asked for move on.
const PROGRESS_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// A model the user clicked.
pub struct Choice {
    pub provider: String,
    pub model: String,
}

/// What the user did in the list.
pub enum Picked {
    Model(Choice),
    /// Asks every provider again, such as after installing a CLI or signing in.
    LookAgain,
    /// Opened or shut a provider's list of models; `key` names it in `folds`.
    Fold {
        key: String,
        open: bool,
    },
}

/// The key a provider's model list is remembered by in the settings' folds.
fn fold_key(provider: &str) -> String {
    format!("models.{provider}")
}

/** Lists every provider with its status and the models it reported. Only
models a CLI or API listed are shown; nothing is filled in from a built-in list. */
pub fn model_list(
    ui: &mut Ui,
    look: &Look,
    catalog: &ModelCatalog,
    agent: &AgentSettings,
    folds: &std::collections::BTreeMap<String, bool>,
) -> Option<Picked> {
    let mut picked = None;
    if catalog.entries.is_empty() {
        widgets::caption(
            ui,
            look,
            "No providers yet. Install a CLI or add an API key in Settings.",
        );
    }
    for entry in &catalog.entries {
        ui.add_space(look.theme.spacing.tight);
        provider_header(ui, look, entry);
        if setup_buttons(ui, look, entry) {
            picked = Some(Picked::LookAgain);
        }
        match &entry.models {
            Models::Loading => listing_progress(ui, look, entry),
            Models::Unavailable => {}
            Models::Failed(error) => {
                ui.label(
                    RichText::new(format!("Could not list models: {error}"))
                        .color(color(look.theme.palette.danger))
                        .small(),
                );
                if !entry.last_listed.is_empty() {
                    widgets::caption(ui, look, "These are the models it listed last time.");
                }
            }
            Models::Ready(models) if models.is_empty() => {
                widgets::caption(ui, look, "It reported no models.")
            }
            Models::Ready(_) => {}
        }
        let offered = entry.offered();
        if offered.is_empty() {
            continue;
        }
        // The chosen model's provider starts open; the others start folded.
        let key = fold_key(&entry.id);
        let open = folds
            .get(&key)
            .copied()
            .unwrap_or(agent.provider == entry.id || agent.provider.is_empty());
        let title = match offered.len() {
            1 => "1 model".to_owned(),
            count => format!("{count} models"),
        };
        let chosen = offered
            .iter()
            .find(|model| agent.provider == entry.id && agent.model == model.id);
        let (flip, rows) = widgets::fold(
            ui,
            look,
            widgets::FoldHeading {
                key: &key,
                kind: widgets::FoldKind::List,
                title: &title,
                detail: "",
                open,
            },
            |ui| {
                if let Some(model) = chosen.filter(|_| !open) {
                    widgets::caption(ui, look, format!("Using {}", model.label));
                }
            },
            |ui| {
                let mut clicked = None;
                for model in offered {
                    let selected = agent.provider == entry.id && agent.model == model.id;
                    if model_row(ui, look, model, selected).clicked() {
                        clicked = Some(Picked::Model(Choice {
                            provider: entry.id.clone(),
                            model: model.id.clone(),
                        }));
                    }
                }
                clicked
            },
        );
        if let Some(Some(choice)) = rows {
            picked = Some(choice);
        }
        if flip {
            picked = Some(Picked::Fold { key, open: !open });
        }
    }
    picked
}

/** What asking a provider for its models is doing, with the seconds it has
taken so far, so a slow first start reads as progress rather than a hang. */
fn listing_progress(ui: &mut Ui, look: &Look, entry: &ProviderEntry) {
    let text = match entry.listing {
        None => "Asking for its models".to_owned(),
        Some(Listing {
            step: ListingStep::Queued,
            ..
        }) => "Waiting for another program to finish starting".to_owned(),
        Some(Listing {
            step: ListingStep::Asking { attempt },
            since,
        }) => {
            let seconds = since.elapsed().as_secs();
            if attempt == 1 {
                format!("Starting it and asking for its models, {seconds} s")
            } else {
                format!("The first try did not answer; asking again, {seconds} s")
            }
        }
    };
    ui.horizontal(|ui| {
        ui.spinner();
        ui.vertical(|ui| {
            widgets::caption(ui, look, text);
            if !entry.last_listed.is_empty() {
                widgets::caption(
                    ui,
                    look,
                    "Until it answers, these are the models it listed last time.",
                );
            }
        });
    });
    ui.ctx().request_repaint_after(PROGRESS_TICK);
}

/** One-click fixes for a provider that is missing or could not list its
models: open its install page, or start its sign-in in a console window. The
user does those steps; Dendri only opens the right place. Returns true when the
user asks Dendri to look again. */
fn setup_buttons(ui: &mut Ui, look: &Look, entry: &ProviderEntry) -> bool {
    let missing = matches!(entry.status, Some(ProviderStatus::Missing { .. }));
    let failed = matches!(entry.models, Models::Failed(_));
    let install = entry.help.install_page.as_deref().filter(|_| missing);
    let sign_in = entry.help.sign_in.as_ref().filter(|_| failed && !missing);
    if install.is_none() && sign_in.is_none() {
        return false;
    }
    let problem_id = ui.scope_id().with(("setup-problem", &entry.id));
    let mut look_again = false;
    ui.horizontal(|ui| {
        ui.add_space(INDENT);
        let mut result = None;
        if let Some(page) = install {
            if widgets::pill_button(ui, look, "Install", Some("plus"), Tone::Accent).clicked() {
                result = Some(dendri_desktop::launch::open(page));
            }
        }
        if let Some(sign_in) = sign_in {
            if widgets::pill_button(ui, look, "Sign in", Some("key"), Tone::Accent).clicked() {
                result = Some(dendri_desktop::launch::console(
                    &sign_in.program,
                    &sign_in.args,
                ));
            }
        }
        if widgets::pill_button(ui, look, "Look again", Some("refresh"), Tone::Ghost).clicked() {
            look_again = true;
        }
        match result {
            Some(Err(error)) => {
                ui.data_mut(|data| {
                    data.insert_temp(problem_id, error.to_string());
                });
            }
            Some(Ok(())) => ui.data_mut(|data| data.remove::<String>(problem_id)),
            None => {}
        }
    });
    if let Some(problem) = ui.data(|data| data.get_temp::<String>(problem_id)) {
        widgets::caption(ui, look, problem);
    }
    look_again
}

fn provider_header(ui: &mut Ui, look: &Look, entry: &ProviderEntry) {
    let palette = &look.theme.palette;
    let (tint, detail) = match &entry.status {
        None => (color(palette.accent_bright), None),
        Some(ProviderStatus::Ready { detail }) => (color(palette.success), Some(detail)),
        Some(ProviderStatus::NeedsSetup { detail }) => (color(palette.warning), Some(detail)),
        Some(ProviderStatus::Missing { detail }) => (color(palette.ink_faint), Some(detail)),
    };
    widgets::status_dot(
        ui,
        tint,
        RichText::new(&entry.name).strong().color(look.ink()),
    );
    let Some(detail) = detail else {
        return;
    };
    if detail.is_empty() {
        return;
    }
    // A margin rather than a row, so long setup hints wrap inside the card.
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: INDENT as i8,
            ..Default::default()
        })
        .show(ui, |ui| widgets::caption(ui, look, detail.as_str()));
    if matches!(entry.status, Some(ProviderStatus::NeedsSetup { .. })) {
        ui.horizontal(|ui| {
            ui.add_space(INDENT);
            if widgets::pill_button(ui, look, "Copy setup text", Some("copy"), Tone::Ghost)
                .clicked()
            {
                ui.ctx().copy_text(detail.clone());
            }
        });
    }
}

fn model_row(ui: &mut Ui, look: &Look, model: &ModelInfo, selected: bool) -> egui::Response {
    let palette = &look.theme.palette;
    let height = look.theme.type_scale.body * 2.6;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let hover = look.ease(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered(),
        look.theme.motion.fast,
    );
    let picked = look.ease(
        ui.ctx(),
        response.id.with("picked"),
        selected,
        look.theme.motion.normal,
    );
    let painter = ui.painter();
    let corner = radius(look.theme.radius.control);
    let fill = color(palette.surface_sunken).gamma_multiply(hover.max(picked * 0.8));
    painter.rect_filled(rect, corner, fill);
    if picked > 0.01 {
        let bar = Rect::from_min_size(
            Pos2::new(rect.left() + 3.0, rect.top() + height * 0.25),
            Vec2::new(3.0, height * 0.5),
        );
        painter.rect_filled(bar, radius(2.0), look.accent().gamma_multiply(picked));
    }
    let text_left = rect.left() + 14.0 + 2.0 * hover;
    let title = painter.layout_no_wrap(
        model.label.clone(),
        egui::FontId::proportional(look.theme.type_scale.body),
        look.ink(),
    );
    let title_y = if model.description.is_empty() {
        rect.center().y - title.size().y / 2.0
    } else {
        rect.top() + 4.0
    };
    painter.galley(Pos2::new(text_left, title_y), title, look.ink());
    if !model.description.is_empty() {
        let room = (rect.right() - text_left - 36.0).max(40.0);
        let description = painter.layout(
            model.description.clone(),
            egui::FontId::proportional(look.theme.type_scale.small),
            look.ink_soft(),
            room,
        );
        let clipped = painter.with_clip_rect(rect.shrink2(Vec2::new(0.0, 2.0)));
        clipped.galley(
            Pos2::new(
                text_left,
                rect.top() + 4.0 + look.theme.type_scale.body + 3.0,
            ),
            description,
            look.ink_soft(),
        );
    }
    let check = Rect::from_center_size(
        Pos2::new(rect.right() - 18.0, rect.center().y),
        Vec2::splat(18.0),
    );
    let frame = IconFrame {
        rect: check,
        color: look.accent(),
        accent: look.accent(),
        hover,
        press: 0.0,
        active: picked,
        time: 0.0,
    };
    icon::paint(painter, "check", &frame);
    response.on_hover_text(if model.id == model.label {
        model.id.clone()
    } else {
        format!("{} ({})", model.label, model.id)
    })
}
