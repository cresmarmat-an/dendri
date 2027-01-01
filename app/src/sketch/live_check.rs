/*!
    Draws on the real screen with the real mouse and looks at the result: a pull
    draws a circle on its pixels, the tools stay in reach in front of the
    drawing layer, the eraser picks two drawings at once and deletes them, and
    the mouse goes through to other apps again once drawing ends. CI runs it on
    Windows and keeps the pictures.
*/

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendri_agent::drawing::Board;
use dendri_agent::{AgentSettings, ControlMode};
use dendri_desktop::{own_window_at, own_window_clicked_at, Button, Desktop};
use egui::{Pos2, Rect, Vec2};
use winit::platform::windows::EventLoopBuilderExtWindows;

use super::tools::{Act, TOOLS};
use super::{Sketch, SketchSettings};
use crate::click_through;
use crate::drawing_layer::{self, DrawingLayer, DrawingView};
use crate::look::Look;
use crate::narrator::SpeechSettings;
use crate::prompt_bar::{self, Place, PromptBar, PromptView, ROW_HEIGHT};
use crate::state::Conversation;
use crate::ui_settings::{DockSide, UiSettings};

/// Dendri's window, for the bar to sit beside, and the bar's width, in points.
const DENDRI: (Pos2, f32) = (Pos2::new(960.0, 420.0), 109.0);
const BAR: f32 = 420.0;
/// Longest a step may take to show, and how often to look.
const PATIENCE: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// Time for a window to hear of a mouse that stands still.
const SETTLING: Duration = Duration::from_millis(700);
/// Longest the whole check may take before the window closes by itself.
const LONGEST: Duration = Duration::from_secs(120);
/// Pixels a drawing may be off by.
const SLACK: f32 = 4.0;

struct Check {
    look: Look,
    settings: UiSettings,
    board: Board,
    sketch: Sketch,
    drawings: DrawingLayer,
    prompt: PromptBar,
    conversation: Conversation,
    done: Receiver<()>,
    started: Instant,
    screen: Sender<(Vec2, f32)>,
}

impl eframe::App for Check {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let monitor = ctx.input(|input| input.viewport().monitor_size);
        let screen = monitor.unwrap_or(Vec2::new(1024.0, 768.0));
        let _ = self.screen.send((screen, ctx.pixels_per_point()));
        let agent = AgentSettings {
            provider: "test".into(),
            model: "test".into(),
            ..AgentSettings::default()
        };
        self.prompt.show_quietly();
        self.prompt.show(
            &ctx,
            PromptView {
                look: &self.look,
                conversation: &mut self.conversation,
                agent: &agent,
                mode: ControlMode::Ask,
                stop_keys: "Esc twice",
                voice_hotkey: "Ctrl+Alt+V",
                show_glimpse: false,
                setup_problem: None,
                speech: &SpeechSettings::default(),
                anchor: anchor(),
                body: (anchor().center(), DENDRI.1 / 4.0),
                side: DockSide::Right,
                screen,
                width: BAR,
                reminders: &[],
                tasks: &[],
                drawings: self.board.any_shown(),
                sketch: &self.sketch,
                board: &self.board,
            },
        );
        self.drawings.show(
            &ctx,
            &DrawingView {
                look: &self.look,
                settings: &self.settings,
                board: &self.board,
                sketch: &self.sketch,
                hold: false,
                hand_at: &|_| false,
            },
        );
        dendri_desktop::guard_frameless_windows();
        if self.done.try_recv().is_ok() || self.started.elapsed() > LONGEST {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn anchor() -> Rect {
    Rect::from_center_size(DENDRI.0, Vec2::splat(DENDRI.1))
}

/// Space the look leaves around the bar and between its buttons.
#[derive(Clone, Copy)]
struct Space {
    room: f32,
    gap: f32,
}

/// The middle of the button for the eraser, in screen pixels.
fn eraser_button(space: Space, screen: Vec2, scale: f32) -> (i32, i32) {
    let Space { room, gap } = space;
    let placed = Place {
        anchor: anchor(),
        side: DockSide::Right,
        screen,
        width: BAR,
        room,
        reaches: click_through::works(),
    }
    .window();
    let content = placed.content.translate(placed.position.to_vec2());
    let last = TOOLS.last().expect("tools");
    assert_eq!(last.act, Act::Erase, "the eraser is in the last column");
    let y = if placed.feed_above {
        content.bottom() - ROW_HEIGHT - gap - super::strip_height(ROW_HEIGHT, gap)
    } else {
        content.top() + ROW_HEIGHT + gap
    };
    let middle = Pos2::new(content.right(), y) + Vec2::new(-ROW_HEIGHT, ROW_HEIGHT) / 2.0;
    let pixels = middle * scale;
    (pixels.x.round() as i32, pixels.y.round() as i32)
}

/// Keeps a picture of the screen with the layers on it.
fn capture(name: &str) {
    dendri_desktop::show_own_windows_in_captures(true);
    std::thread::sleep(Duration::from_millis(100));
    let shot = dendri_desktop::capture(None, (0, 0), u32::MAX).expect("a picture of the screen");
    dendri_desktop::show_own_windows_in_captures(false);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/draw-check");
    std::fs::create_dir_all(&folder).expect("the picture folder");
    shot.image
        .save(folder.join(name))
        .expect("the picture is saved");
}

/** Waits for what was done to show, for a computer that draws slowly takes its
time. `is_done` says what is still wrong, which ends the check when it lasts. */
fn wait_until(is_done: impl Fn() -> Result<(), String>) {
    let started = Instant::now();
    while let Err(wrong) = is_done() {
        assert!(started.elapsed() < PATIENCE, "{wrong}");
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// Fine when `holds`, or else `wrong` with what there is instead.
fn when<Found: std::fmt::Debug>(holds: bool, wrong: &str, found: Found) -> Result<(), String> {
    if holds {
        return Ok(());
    }
    Err(format!("{wrong}: {found:?}"))
}

/** Keeps what the windows hear of the mouse, moves aside, and prints it when a
step fails: a click that never arrives leaves no other trace. */
#[derive(Clone, Default)]
struct Diary(Arc<Mutex<Pages>>);

#[derive(Default)]
struct Pages {
    heard: Vec<String>,
    /// How often each window was drawn, and when last.
    drawn: BTreeMap<String, (usize, Duration)>,
}

impl Diary {
    fn keep(&self, ctx: &egui::Context, started: Instant) {
        let pages = Arc::clone(&self.0);
        let note = move |ui: &mut egui::Ui| {
            let now = started.elapsed();
            let (window, heard) = ui.input(|input| {
                let window = input.viewport().title.clone().unwrap_or_default();
                let heard = input.events.iter().filter(|event| {
                    use egui::Event::{PointerButton, PointerGone, WindowFocused};
                    matches!(event, PointerButton { .. } | PointerGone | WindowFocused(_))
                });
                let heard: Vec<_> = heard.map(|event| format!("{event:?}")).collect();
                let last_move = input.events.iter().rev().find_map(|event| match event {
                    egui::Event::PointerMoved(at) => Some(*at),
                    _ => None,
                });
                let held = input.pointer.any_down();
                let quiet = heard.is_empty() && last_move.is_none();
                let heard = (!quiet)
                    .then(|| format!("{now:?} {window}: to {last_move:?}, {heard:?}, held {held}"));
                (window, heard)
            });
            let mut pages = pages.lock().expect("the diary");
            pages.heard.extend(heard);
            let (times, last) = pages.drawn.entry(window).or_default();
            *times += 1;
            *last = now;
        };
        ctx.on_begin_pass("mouse diary", Arc::new(note));
    }
}

impl Drop for Diary {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let pages = self.0.lock().expect("the diary");
            let cursor = dendri_desktop::global_cursor();
            let under = cursor.map(|(x, y)| own_window_clicked_at(x, y));
            eprintln!("The mouse is at {cursor:?} over {under:?}.");
            eprintln!("Drawn how often, and when last: {:?}", pages.drawn);
            eprintln!("What the windows heard:\n{}", pages.heard.join("\n"));
        }
    }
}

/// Uses the mouse as a person would, and checks each step.
fn use_the_mouse(sketch: &Sketch, board: &Board, space: Space, (screen, scale): (Vec2, f32)) {
    let mut mouse = Desktop::new().expect("a mouse");
    let reaches = |at: (i32, i32), wanted: &str, wrong: &str| {
        wait_until(|| {
            let window = own_window_clicked_at(at.0, at.1);
            let holds = window
                .as_deref()
                .is_some_and(|title| title.starts_with(wanted));
            when(holds, wrong, window)
        });
    };
    sketch.start();
    sketch.choose(super::tools::tool("circle"));
    reaches(
        (300, 200),
        drawing_layer::TITLE,
        "the layer does not catch the mouse",
    );
    let (x, y) = eraser_button(space, screen, scale);
    mouse.move_to(x, y, true).expect("the mouse moves");
    reaches((x, y), prompt_bar::TITLE, "no tools before drawing");

    let circles = [
        ((100, 120), (260, 240)),
        ((300, 120), (460, 240)),
        ((100, 300), (260, 420)),
    ];
    for (count, (from, to)) in circles.into_iter().enumerate() {
        mouse.drag(from, to).expect("the mouse drags");
        wait_until(|| {
            let marks = board.users_marks();
            let drawn: Vec<_> = marks.iter().map(|mark| mark.bounds()).collect();
            when(drawn.len() == count + 1, "a pull drew no circle", drawn)
        });
    }
    let bounds = board.users_marks()[0].bounds();
    for (is, wanted) in bounds.into_iter().zip([100.0, 120.0, 260.0, 240.0]) {
        assert!((is - wanted).abs() <= SLACK, "{is} is not {wanted}");
    }
    capture("user-drawing.png");

    // The layer was just clicked on, and the tools are still in front of it.
    mouse.move_to(x, y, true).expect("the mouse moves");
    reaches((x, y), prompt_bar::TITLE, "no tools after drawing");
    // Nothing tells from outside that the window has heard where the mouse is.
    std::thread::sleep(SETTLING);
    mouse.click(Button::Left, 1).expect("the mouse clicks");
    wait_until(|| {
        let tool = sketch.tool().act;
        when(tool == Act::Erase, "the click missed the eraser", tool)
    });
    mouse.drag((60, 90), (500, 260)).expect("the mouse drags");
    wait_until(|| {
        let picked = sketch.picked();
        when(picked.len() == 2, "the box is over two circles", picked)
    });
    capture("user-picking.png");
    sketch.delete(board, Instant::now());
    assert_eq!(board.shown_ids().len(), 1);

    sketch.end();
    wait_until(|| {
        let window = own_window_clicked_at(300, 200);
        when(window.is_none(), "the layer keeps the mouse", window)
    });
    assert!(board.any_shown(), "what was drawn stays");
    assert!(!own_window_at(180, 300), "the mouse goes through a drawing");
}

#[test]
#[ignore = "moves the mouse; CI runs it on Windows"]
fn the_mouse_draws_picks_and_comes_back() {
    let settings = UiSettings::default();
    let look = Look {
        reduce_motion: true,
        ..Look::built_in(dendri_core::Shade::Light)
    };
    let sketch = Sketch::new(SketchSettings::default());
    let board = Board::new(true);
    let diary = Diary::default();
    let (finish, done) = channel();
    let (screen, measured) = channel();
    let hand = std::thread::spawn({
        let (sketch, board) = (sketch.clone(), board.clone());
        let diary = diary.clone();
        let space = Space {
            room: prompt_bar::shadow_room(&look),
            gap: look.theme.spacing.normal,
        };
        move || {
            let size = measured
                .recv_timeout(LONGEST)
                .expect("the window opens and knows its screen");
            // Told even when a step fails, so the window never stays open.
            struct Finish(Sender<()>);
            impl Drop for Finish {
                fn drop(&mut self) {
                    let _ = self.0.send(());
                }
            }
            let _finish = Finish(finish);
            let _diary = diary;
            use_the_mouse(&sketch, &board, space, size);
        }
    });
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..crate::native_options(&settings)
    };
    let check = Check {
        look,
        settings,
        board,
        sketch,
        drawings: DrawingLayer::default(),
        prompt: PromptBar::default(),
        conversation: Conversation::default(),
        done,
        started: Instant::now(),
        screen,
    };
    let started = check.started;
    let open = move |creation: &eframe::CreationContext<'_>| {
        diary.keep(&creation.egui_ctx, started);
        Ok(Box::new(check) as Box<dyn eframe::App>)
    };
    eframe::run_native("Dendri", options, Box::new(open)).expect("the layers open");
    hand.join().expect("every step went as it should");
}
