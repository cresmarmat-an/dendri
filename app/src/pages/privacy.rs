// What goes to the user's AI, what stays on this computer and where, and the whole policy.
use dendri_agent::{AgentSettings, ControlSettings};
use dendri_core::tr;
use dendri_desktop::launch;
use egui::Ui;

use crate::page::{Command, Page, PageContext};
use crate::widgets::{self, Tone};

/// The whole policy, in the project's repository.
const POLICY: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/PRIVACY.md");

pub fn register() -> Page {
    Page {
        id: "privacy",
        title: "Privacy",
        icon: "shield",
        order: 42,
        show,
    }
}

/// One thing Dendri sends or keeps, and what to know about it.
struct Fact {
    title: &'static str,
    detail: &'static str,
}

/// Everything that can go to the chosen AI with a request.
const SENT: &[Fact] = &[
    Fact {
        title: "What you ask",
        detail: "Your words, typed or spoken as text, with the recent conversation and the notes from Memory that fit.",
    },
    Fact {
        title: "What is on your screen",
        detail: "Screenshots and the names of buttons and fields, only while Dendri works on something you asked.",
    },
    Fact {
        title: "What you hand over",
        detail: "Text you select and ask about, and files you drop on Dendri.",
    },
    Fact {
        title: "What it looks up",
        detail: "Only the parts of earlier tasks and notes that fit, when you ask about something from before. History turns this off.",
    },
    Fact {
        title: "What actions report",
        detail: "Results such as the output of a terminal command.",
    },
];

/// Everything Dendri keeps, and how to clear it.
const KEPT: &[Fact] = &[
    Fact {
        title: "Conversation",
        detail: "Kept so follow-ups make sense. Start fresh in General deletes it, or turn off Remember the conversation there.",
    },
    Fact {
        title: "Memory notes",
        detail: "Short notes about how you like things done. Search, change or delete them in Memory.",
    },
    Fact {
        title: "History",
        detail: "What you asked and what Dendri did for it. Search it, clear it, turn it off or choose how long it stays in History.",
    },
    Fact {
        title: "Reminders",
        detail: "Until they are done or you delete them in Reminders.",
    },
    Fact {
        title: "Settings and workflows",
        detail: "Your choices on these pages and the tasks you saved.",
    },
    Fact {
        title: "Logs",
        detail: "What Dendri did, with timings and errors, for this start and the one before.",
    },
    Fact {
        title: "API keys",
        detail: "In Windows Credential Manager under your account, never in a file.",
    },
    Fact {
        title: "Not kept",
        detail: "Screenshots, text you select and sound from your microphone are never saved.",
    },
];

fn show(ui: &mut Ui, page: &mut PageContext<'_>) {
    let look = page.look;
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "In short");
        widgets::caption(
            ui,
            look,
            "Dendri has no account, no server of its own and no tracking. What it keeps stays on this computer. What it sends goes only to the AI you choose, when you ask for something.",
        );
        ui.add_space(look.theme.spacing.normal);
        ui.horizontal_wrapped(|ui| {
            if widgets::pill_button(ui, look, "Read the full policy", Some("info"), Tone::Raised)
                .clicked()
            {
                open(page, POLICY);
            }
            if widgets::pill_button(
                ui,
                look,
                "Open Dendri's folder",
                Some("search"),
                Tone::Raised,
            )
            .clicked()
            {
                let folder = page.paths.data_dir().display().to_string();
                open(page, &folder);
            }
        });
    });

    ui.add_space(look.theme.spacing.loose);
    let agent: AgentSettings = page.get();
    let provider = page
        .catalog
        .entries
        .iter()
        .find(|entry| entry.id == agent.provider)
        .map(|entry| entry.name.as_str());
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "What goes to your AI");
        match provider {
            Some(name) => widgets::caption(
                ui,
                look,
                tr!("Right now that is {}. Its maker handles what it gets under its own privacy policy.", name),
            ),
            None => widgets::caption(ui, look, "You have not chosen one yet, so nothing goes anywhere."),
        }
        facts(ui, page, SENT);
        let mut control: ControlSettings = page.get();
        let before = control.privacy_shield;
        widgets::setting_row(
            ui,
            look,
            "Privacy shield",
            "Dendri doesn't look at private browser windows or password managers, and never types into a password box.",
            |ui| widgets::toggle(ui, look, &mut control.privacy_shield),
        );
        if control.privacy_shield != before {
            page.update::<ControlSettings>(|settings| {
                settings.privacy_shield = control.privacy_shield;
            });
            page.command(Command::ApplyControl);
        }
    });

    ui.add_space(look.theme.spacing.loose);
    widgets::card(ui, look, |ui| {
        widgets::heading(ui, look, "What stays on this computer");
        facts(ui, page, KEPT);
    });
}

fn facts(ui: &mut Ui, page: &PageContext<'_>, facts: &[Fact]) {
    for fact in facts {
        widgets::fact(ui, page.look, fact.title, fact.detail);
    }
}

/// Opens a page or folder, or says why it did not open.
fn open(page: &mut PageContext<'_>, target: &str) {
    if let Err(error) = launch::open(target) {
        tracing::warn!(%error, "a page or folder did not open");
        *page.notice = Some("Windows could not open it.".into());
    }
}
