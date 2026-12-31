/*!
    Opens the real layers over the real screen and looks at the result: that a
    drawing lands on its exact pixels, the small Dendri comes to draw it, and a
    drawing leaves with the window it was made on while a kept one stays. CI
    runs it on Windows and keeps the pictures.
*/

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use dendri_agent::drawing::{read_item, Board, Surface};
use dendri_desktop::controls::Controls;
use dendri_desktop::ScreenRect;
use serde_json::json;
use winit::platform::windows::EventLoopBuilderExtWindows;

use super::{DrawingLayer, DrawingView};
use crate::look::Look;
use crate::pointer_layer::{LayerView, PointerLayer};
use crate::sketch::{Sketch, SketchSettings};
use crate::state::Conversation;
use crate::ui_settings::UiSettings;

/// The window drawn on: its left, top, width and height in pixels.
const WINDOW: [i32; 4] = [120, 120, 500, 360];
/// When each step happens, in seconds after the first frame.
const DRAW_AT: f32 = 1.0;
const FIRST_LOOK_AT: f32 = 2.2;
const SECOND_LOOK_AT: f32 = 6.0;
const CLOSE_WINDOW_AT: f32 = 6.5;
const END_AT: f32 = 9.0;

struct Check {
    look: Look,
    settings: UiSettings,
    board: Board,
    sketch: Sketch,
    drawings: DrawingLayer,
    pointer: PointerLayer,
    conversation: Conversation,
    window: Child,
    started: Option<Instant>,
    step: usize,
    left: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

/// A plain window of another program, for something to draw on.
fn other_window() -> Child {
    let [x, y, width, height] = WINDOW;
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $form = New-Object System.Windows.Forms.Form; \
         $form.Text = 'Something to draw on'; $form.StartPosition = 'Manual'; $form.TopMost = $true; \
         $form.Bounds = New-Object System.Drawing.Rectangle({x}, {y}, {width}, {height}); \
         [void]$form.ShowDialog()"
    );
    Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .spawn()
        .expect("PowerShell opens a window")
}

fn draw(board: &Board) {
    let display = dendri_desktop::displays().expect("a display")[0].clone();
    let controls = Controls::default();
    let surface = Surface {
        display: ScreenRect::from(&display),
        ratio: 1.0,
        scale: f64::from(display.scale),
        controls: &controls,
        look_closer: &|_| Err("nothing is shown larger here".to_owned()),
        drawn: &|_| None,
    };
    let items = [
        json!({ "shape": "line", "name": "line", "x": 200, "y": 300, "to_x": 540, "to_y": 300, "color": "red", "thickness": 12 }),
        json!({ "shape": "arrow", "name": "kept", "x": 1000, "y": 600, "to_x": 760, "to_y": 420, "color": "blue", "thickness": 8, "text": "This one stays", "keep": true }),
    ];
    for item in items {
        board.add(
            read_item(&item, &surface).expect("a drawing"),
            Instant::now(),
        );
    }
}

/// Takes a picture of the screen with the layers on it.
fn capture(name: &str) -> image::RgbaImage {
    dendri_desktop::show_own_windows_in_captures(true);
    std::thread::sleep(Duration::from_millis(100));
    let shot = dendri_desktop::capture(None, (0, 0), u32::MAX).expect("a picture of the screen");
    dendri_desktop::show_own_windows_in_captures(false);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/draw-check");
    std::fs::create_dir_all(&folder).expect("the picture folder");
    shot.image
        .save(folder.join(name))
        .expect("the picture is saved");
    shot.image
}

impl eframe::App for Check {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let elapsed = self
            .started
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let pen = self.drawings.show(
            &ctx,
            &DrawingView {
                look: &self.look,
                settings: &self.settings,
                board: &self.board,
                sketch: &self.sketch,
                hold: false,
                hand_at: &|spot| self.pointer.stands_at(spot),
            },
        );
        self.pointer.show(
            &ctx,
            LayerView {
                look: &self.look,
                conversation: &self.conversation,
                enabled: true,
                pen,
                pointer_speed: 1.0,
                home: Some((900, 700)),
            },
        );
        let due = [
            DRAW_AT,
            FIRST_LOOK_AT,
            SECOND_LOOK_AT,
            CLOSE_WINDOW_AT,
            END_AT,
        ];
        if due.get(self.step).is_some_and(|at| elapsed >= *at) {
            match self.step {
                0 => draw(&self.board),
                1 => {
                    capture("drawing.png");
                }
                2 => {
                    let picture = capture("drawn.png");
                    let [red, green, blue, _] = picture.get_pixel(360, 300).0;
                    assert!(
                        red > 230 && green < 25 && blue < 25,
                        "the line is not at (360, 300): {red}, {green}, {blue}"
                    );
                }
                3 => self.window.kill().expect("the other window closes"),
                _ => {
                    let left = self.board.on_screen(
                        Instant::now(),
                        Duration::from_secs(60),
                        Duration::ZERO,
                        false,
                    );
                    let names = left.iter().map(|shown| shown.drawing.name.clone());
                    self.left.lock().expect("the list").extend(names);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            self.step += 1;
        }
        ctx.request_repaint_after(Duration::from_millis(30));
    }
}

#[test]
#[ignore = "opens windows on the screen; CI runs it on Windows"]
fn drawings_land_on_their_pixels_and_leave_with_their_window() {
    let settings = UiSettings {
        highlight_secs: 30.0,
        ..UiSettings::default()
    };
    let left = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
    let check = Check {
        look: Look {
            reduce_motion: false,
            ..Look::built_in(dendri_core::Shade::Light)
        },
        board: Board::new(true),
        sketch: Sketch::new(SketchSettings::default()),
        drawings: DrawingLayer::default(),
        pointer: PointerLayer::default(),
        conversation: Conversation::default(),
        window: other_window(),
        started: None,
        step: 0,
        left: std::sync::Arc::clone(&left),
        settings,
    };
    // The other window is up before anything is drawn over it.
    std::thread::sleep(Duration::from_secs(5));
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..crate::native_options(&check.settings)
    };
    eframe::run_native("Dendri", options, Box::new(|_| Ok(Box::new(check))))
        .expect("the layers open");
    assert_eq!(*left.lock().expect("the list"), ["kept"]);
}
