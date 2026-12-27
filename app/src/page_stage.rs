/*!
    Everything a page needs to be drawn without the app around it, for tests
    that check pages and write pictures of them.
*/

use std::path::{Path, PathBuf};

use dendri_agent::plans::said;
use dendri_core::{AppPaths, SettingsStore, Shade};
use dendri_desktop::speaker::{own_voices, VoiceInfo};
use dendri_desktop::when;
use egui::{Pos2, Rect, Ui, Vec2};

use crate::activity::{Action, Activity, Ended, Record, Source};
use crate::events::ListingStep;
use crate::hearing_download::HearingDownload;
use crate::look::Look;
use crate::page::{Command, PageContext};
use crate::saved_data::SavedData;
use crate::software_render::SoftwareRenderer;
use crate::state::{ModelCatalog, ProviderTest};
use crate::workflows::{parts, Workflow, WorkflowSettings};

/// A page's surroundings, with settings in a folder of their own.
pub struct Stage {
    folder: PathBuf,
    paths: AppPaths,
    pub look: Look,
    pub settings: SettingsStore,
    catalog: ModelCatalog,
    memory: dendri_agent::Memory,
    pub reminders: dendri_agent::plans::Reminders,
    history: dendri_agent::History,
    pub activity: Activity,
    pub saved: SavedData,
    hearing: HearingDownload,
    provider_test: Option<ProviderTest>,
    pub commands: Vec<Command>,
    pub notice: Option<String>,
}

impl Stage {
    /// Fresh settings and nothing connected. `name` keeps tests out of each other's folder.
    pub fn new(name: &str, shade: Shade) -> Self {
        let folder =
            std::env::temp_dir().join(format!("dendri-stage-{name}-{}", std::process::id()));
        let saved = SavedData::for_tests();
        Self {
            paths: AppPaths::at(
                Path::new(
                    "C:\\Users\\Somebody With A Name\\AppData\\Roaming\\Cresmar\\Dendri\\config",
                ),
                Path::new("C:\\Users\\Somebody With A Name\\AppData\\Local\\Cresmar\\Dendri\\data"),
            ),
            look: Look::built_in(shade),
            settings: SettingsStore::load(&folder.join("settings.toml"))
                .expect("settings start empty"),
            catalog: ModelCatalog::default(),
            memory: dendri_agent::Memory::new(saved.archive.clone()),
            reminders: dendri_agent::plans::Reminders::default(),
            history: dendri_agent::History::new(saved.archive.clone()),
            activity: Activity::new(saved.archive.clone()),
            saved,
            hearing: HearingDownload::new(std::env::temp_dir(), None),
            provider_test: None,
            commands: Vec::new(),
            notice: None,
            folder,
        }
    }

    /** Providers in every state there is: ready, being asked, waiting and
    missing, with long paths and a key test under way. */
    pub fn fill_catalog(&mut self) {
        let providers = [
            ("agy", "Gemini (Antigravity CLI)", "C:\\Users\\Somebody With A Name\\AppData\\Local\\agy\\bin\\agy.exe, connected to Dendri's tools", true),
            ("claude-cli", "Claude (Claude Code CLI)", "C:\\Users\\Somebody With A Name\\.local\\bin\\claude.exe", true),
            ("codex-cli", "OpenAI (Codex CLI)", "C:\\Users\\Somebody With A Name\\AppData\\Roaming\\npm\\codex.cmd", true),
            ("local:ollama", "Ollama (on this computer)", "Not running at http://localhost:11434/v1. Start Ollama, then download a model, such as with `ollama pull qwen3`.", false),
            ("local:lmstudio", "LM Studio (on this computer)", "Not running at http://localhost:1234/v1. Open LM Studio, load a model and turn on its local server.", false),
        ];
        let models = |names: &[&str]| {
            Ok(names
                .iter()
                .map(|name| dendri_agent::ModelInfo {
                    id: (*name).to_owned(),
                    label: (*name).to_owned(),
                    description: String::new(),
                })
                .collect())
        };
        /* The second look finds Codex being asked again and Antigravity waiting
        its turn, so pictures show live progress over the last list. */
        for generation in [1, 2] {
            self.catalog.reset(
                generation,
                providers.iter().map(|(id, name, _, program)| {
                    (
                        (*id).to_owned(),
                        (*name).to_owned(),
                        dendri_agent::ProviderHelp {
                            is_program: *program,
                            ..Default::default()
                        },
                    )
                }),
            );
            for (id, _, detail, program) in providers {
                let detail = detail.to_owned();
                let status = if program {
                    dendri_agent::ProviderStatus::Ready { detail }
                } else {
                    dendri_agent::ProviderStatus::Missing { detail }
                };
                self.catalog.set_status(generation, id, status);
            }
            self.catalog.set_models(
                generation,
                "claude-cli",
                models(&["Opus", "Sonnet", "Haiku"]),
            );
            if generation == 1 {
                self.catalog
                    .set_models(generation, "codex-cli", models(&["Large", "Small"]));
            }
        }
        self.catalog
            .set_listing(2, "codex-cli", ListingStep::Asking { attempt: 2 });
        self.catalog.set_listing(2, "agy", ListingStep::Queued);
        self.settings
            .update(|agent: &mut dendri_agent::AgentSettings| {
                agent.provider = "claude-cli".into();
                agent.model = "Sonnet".into();
            })
            .expect("the chosen model is stored");
        self.provider_test = Some(ProviderTest {
            running: true,
            result: None,
        });
    }

    /// A few tasks in every state there is, a moment and a day ago.
    pub fn fill_history(&self) {
        let now = chrono::Local::now().timestamp();
        let action = |tool: &str, what: &str, problem: Option<&str>| Action {
            tool: tool.into(),
            what: (!what.is_empty()).then(|| what.to_owned()),
            problem: problem.map(str::to_owned),
        };
        let records = [
            (
                86_400,
                "find my latest invoice",
                Source::Asked,
                Ended::Stopped,
                9,
            ),
            (
                7_200,
                "sort my Downloads by type",
                Source::Schedule,
                Ended::Failed,
                41,
            ),
            (
                600,
                "open Notepad and write a packing list for three days",
                Source::Asked,
                Ended::Finished,
                75,
            ),
        ];
        for (ago, asked, source, ended, took) in records {
            self.activity
                .add(&Record {
                    at: now - ago,
                    took,
                    source,
                    asked: Some(asked.into()),
                    model: "Sonnet".into(),
                    actions: vec![
                        action("open_app", "Open Notepad", None),
                        action("type_text", "Type \"Shirts, socks, charger\"", None),
                        action("type_text", "", None),
                        action("click", "Click \"Save\"", Some("Declined")),
                    ],
                    reply: Some("Your packing list is in Notepad.".into()),
                    ended,
                })
                .expect("the history is in memory");
        }
        for note in [
            "Keeps invoices in Documents, Invoices.",
            "Likes to be called Sam.",
        ] {
            self.memory.remember(note).expect("the notes are in memory");
        }
    }

    /// What a page is given.
    pub fn page(&mut self) -> PageContext<'_> {
        PageContext {
            look: &self.look,
            settings: &mut self.settings,
            catalog: &self.catalog,
            paths: &self.paths,
            hotkey_problems: &[],
            memory: &self.memory,
            history: &self.history,
            activity: &self.activity,
            saved: &self.saved,
            voices: some_voices,
            reminders: &self.reminders,
            hearing: &self.hearing,
            bridge_error: None,
            provider_test: self.provider_test.as_ref(),
            commands: &mut self.commands,
            notice: &mut self.notice,
        }
    }

    /** Runs two frames of `size` points without painting them. Rows decide how
    to lay out from the frame before, so the second is the one to judge. */
    pub fn run(&mut self, size: Vec2, draw: impl FnMut(&mut Ui, &mut PageContext<'_>)) {
        self.frames(2, false, size, 1.0, draw);
    }

    /// What `draw` looks like once it has settled, on a plain dark desktop.
    pub fn picture(
        &mut self,
        size: Vec2,
        scale: f32,
        draw: impl FnMut(&mut Ui, &mut PageContext<'_>),
    ) -> image::RgbaImage {
        self.frames(3, true, size, scale, draw)
    }

    /// Reminders and workflows of every kind, so their pages have something to show.
    pub fn fill_plans(&mut self) {
        let now = when::now();
        for words in [
            "remind me tomorrow at 3 pm to call Mom",
            "remind me every weekday at 9 am to send the daily report",
        ] {
            let said = said::reminder(words, now).expect("a clear reminder");
            self.reminders
                .add(&said.text, said.timing, now)
                .expect("a new reminder");
        }
        self.settings
            .update(|workflows: &mut WorkflowSettings| {
                let friday = said::time("every Friday at 5 pm", now).expect("a clear time");
                let sort = Workflow::written("Sort my Downloads folder by type");
                workflows.plan(sort, friday, true, now);
                workflows.saved.push(Workflow {
                    name: "Send a message".into(),
                    parts: parts(
                        "send hi to John on Messenger",
                        "send good morning to Maria on Messenger",
                    ),
                    steps: vec!["Open Messenger".into()],
                    schedule: None,
                });
            })
            .expect("workflows can be stored");
    }

    fn frames(
        &mut self,
        count: usize,
        paint: bool,
        size: Vec2,
        scale: f32,
        mut draw: impl FnMut(&mut Ui, &mut PageContext<'_>),
    ) -> image::RgbaImage {
        let ctx = egui::Context::default();
        self.look.apply(&ctx);
        ctx.set_pixels_per_point(scale);
        let mut renderer = SoftwareRenderer::default();
        let mut picture = image::RgbaImage::default();
        for frame in 1..=count {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut page = self.page();
            let mut output = ctx.run_ui(input, |ui| draw(ui, &mut page));
            renderer.update(&output.textures_delta);
            output.textures_delta.clear();
            // Drawing takes far longer than laying out, so only a picture's last frame is drawn.
            if paint && frame == count {
                let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
                picture = renderer.render(
                    &shapes,
                    output.pixels_per_point,
                    (size.x * scale).round() as u32,
                    (size.y * scale).round() as u32,
                    [40, 40, 48, 255],
                );
            }
        }
        picture
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // Nothing is written unless a test saves its settings.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Dendri's own voices and one from Windows, as most computers have.
fn some_voices() -> Vec<VoiceInfo> {
    let mut voices = own_voices();
    voices.push(VoiceInfo {
        id: "windows".into(),
        name: "Microsoft Rosa".into(),
        group: "From Windows".into(),
        about: "en-US".into(),
    });
    voices
}

/// Where a test that writes pictures puts them; nothing when none are wanted.
pub fn picture_folder() -> Option<PathBuf> {
    let folder = std::env::var_os("DENDRI_SNAPSHOT_DIR").map(PathBuf::from)?;
    std::fs::create_dir_all(&folder).expect("the picture folder can be made");
    Some(folder)
}

/// Whether to draw the picture called `id`: `DENDRI_SNAPSHOT_PAGES` can name a few, such as `models,keys`.
pub fn wanted(id: &str) -> bool {
    let only = std::env::var("DENDRI_SNAPSHOT_PAGES").unwrap_or_default();
    only.is_empty() || only.split(',').any(|page| page == id)
}
