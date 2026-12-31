use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use dendri_core::tr;
use dendri_desktop::change::{self, Change};
use dendri_desktop::controls::{Control, Controls};
use dendri_desktop::mouse_watch::moved_beyond;
use dendri_desktop::{
    Desktop, DesktopError, HiddenOwnWindows, Reach, Route, ScreenRect, Screenshot, Ways, WindowAt,
};
use image::RgbaImage;
use serde_json::{json, Value};

use crate::drawing::{self, marks, Author, Board, Drawing, Picture, Surface};
use crate::files::Handed;
use crate::mark::Locate;
use crate::memory::Memory;
use crate::past::Past;
use crate::plans::{PlannedTasks, Reminders};
use crate::provider::Glimpse;
use crate::settings::{ControlMode, ControlSettings, AUTOMATION_ONLY_APPS};
use crate::AgentError;

/// First wait after an action before looking, for the app to start reacting.
const FIRST_GLANCE: Duration = Duration::from_millis(80);
/// Gap between the looks that tell whether the screen still moves.
const BETWEEN_GLANCES: Duration = Duration::from_millis(60);
/// Changed part of the screen, as a share of it, up to which only that part is sent.
const PART_SHARE: f32 = 0.5;
/// Pixels of surroundings kept around a changed part, so the model can place it.
const PART_PAD: u32 = 24;

/// Argument every acting tool takes: the model's reason, shown to the user live.
pub const INTENT: &str = "intent";

/// Whether a tool only looks or changes something on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads state; never needs permission.
    Observe,
    /// Moves the pointer, clicks or types; asks first unless control mode is autonomous.
    Act,
    /// Runs a terminal command; asks first unless control mode is autonomous.
    Command,
    /// Changes only Dendri's own notes on this computer; never needs permission.
    Local,
    /// Draws on Dendri's own layer for the user to see; changes nothing else and never needs permission.
    Show,
}

impl ToolKind {
    /// Acting tools and commands change the computer, so they wait for the user to stop talking and explain themselves.
    pub fn changes_things(self) -> bool {
        matches!(self, Self::Act | Self::Command)
    }

    /// Whether a call of this kind needs the user's yes under `control`.
    pub fn needs_yes(self, control: &ControlSettings) -> bool {
        match self {
            Self::Act | Self::Command => control.mode == ControlMode::Ask,
            Self::Observe | Self::Local | Self::Show => false,
        }
    }
}

/// What a tool hands back to the model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutput {
    pub text: String,
    /// Encoded image and its MIME type.
    pub image: Option<(Vec<u8>, &'static str)>,
    /** The tool already knows what it did, so no look at the screen follows,
    such as opening an app that has not appeared yet. */
    pub settled: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// State shared by tool calls during a run. Lives on the executor's thread.
pub struct ToolContext {
    pub desktop: Desktop,
    /// Reaches apps without the user's pointer.
    pub reach: Reach,
    pub control: ControlSettings,
    /// The last screenshot, used to map its coordinates back to the screen.
    pub last_screenshot: Option<Screenshot>,
    /// The controls listed with the last screenshot, which the model names by number.
    pub controls: Controls,
    /// Where Dendri's own pointer is, in screen pixels; the user's pointer is theirs.
    pub hand_at: Option<(i32, i32)>,
    /// Lines for the user about this call, such as a borrowed pointer, shown as it runs.
    pub notices: Vec<String>,
    /// A small copy of the last look, waiting to be shown in the live view.
    pub glimpse: Option<Glimpse>,
    /// What Dendri has learned about the user, for the `remember` tool.
    pub memory: Memory,
    /// What Dendri has drawn on the screen for the user.
    pub board: Board,
    /// Files the user handed over, the only ones tools open.
    pub handed: Handed,
    pub reminders: Reminders,
    /// Tasks for later, on their way to the app.
    pub planned: PlannedTasks,
    /// Earlier tasks, for the `search_past` tool.
    pub past: Past,
    /// The run the current call belongs to; long tools stop when it is cancelled.
    pub run: tokio_util::sync::CancellationToken,
}

impl ToolContext {
    /**
        Maps screenshot coordinates to the screen. Without a screenshot yet the
        numbers are treated as screen pixels.
    */
    pub fn to_screen(&self, x: f64, y: f64) -> (i32, i32) {
        match &self.last_screenshot {
            Some(shot) => shot.to_screen(x as f32, y as f32),
            None => (x.round() as i32, y.round() as i32),
        }
    }

    /** Reads the drawings of a call, placed on the display the last screenshot
    shows. One may join another of the same call by its name. */
    pub fn read_drawings(&self, tool: &str, items: &[&Value]) -> Result<Vec<Drawing>, AgentError> {
        let shot = self
            .last_screenshot
            .as_ref()
            .ok_or(AgentError::NoScreenshot)?;
        let look_closer = |area| self.look_closer(shot.display.index, area);
        let mut drawings: Vec<Drawing> = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let surface = Surface {
                display: ScreenRect::from(&shot.display),
                ratio: f64::from(shot.ratio),
                scale: f64::from(shot.display.scale.max(0.5)),
                controls: &self.controls,
                look_closer: &look_closer,
                drawn: &|name| {
                    drawing::place_of(&drawings, name).or_else(|| self.board.place(name))
                },
            };
            let read = drawing::read_item(item, &surface).map_err(|problem| {
                let which = if items.len() > 1 {
                    format!("drawing {}: ", index + 1)
                } else {
                    String::new()
                };
                AgentError::BadArguments {
                    tool: tool.to_owned(),
                    detail: format!("{which}{problem}"),
                }
            })?;
            drawings.push(read);
        }
        Ok(drawings)
    }

    /// A sharp picture of `area`, taken from the screen itself rather than the smaller screenshot.
    fn look_closer(&self, display: usize, area: ScreenRect) -> Result<Picture, String> {
        let shot = dendri_desktop::capture(Some(display), (area.x, area.y), u32::MAX)
            .map_err(|error| error.to_string())?;
        let offset = |at: i32, start: i32| u32::try_from(at - start).unwrap_or_default();
        let part = image::imageops::crop_imm(
            &shot.image,
            offset(area.x, shot.display.x),
            offset(area.y, shot.display.y),
            area.width.unsigned_abs(),
            area.height.unsigned_abs(),
        )
        .to_image();
        Ok(Picture::from(part))
    }

    /**
        Captures the display under the pointer (or `display`), remembers it for
        coordinate mapping and the live view, and returns it for the model.
    */
    pub fn look(&mut self, display: Option<usize>) -> Result<ToolOutput, AgentError> {
        if let Some(refusal) = self.shielded() {
            return Ok(refusal);
        }
        let started = Instant::now();
        let shot = self.shoot(display)?;
        let captured = started.elapsed();
        self.present(shot, None, started, captured)
    }

    /**
        Looks again after an action: waits until the screen holds still (or the
        longest wait passes), then hands back only what changed, or says that
        nothing did, so the model knows whether the action worked.
    */
    pub fn look_after_action(&mut self) -> Result<ToolOutput, AgentError> {
        if let Some(refusal) = self.shielded() {
            return Ok(refusal);
        }
        let Some(display) = self.last_screenshot.as_ref().map(|shot| shot.display.index) else {
            return self.look(None);
        };
        let started = Instant::now();
        let shot = self.settled_shot(display, started)?;
        let captured = started.elapsed();
        let change = self
            .last_screenshot
            .as_ref()
            .map(|before| change::compare(&before.image, &shot.image));
        self.present(shot, change, started, captured)
    }

    /// What the model hears instead of a screenshot when the window in front is private.
    fn shielded(&mut self) -> Option<ToolOutput> {
        let reason = self.private_in_front()?;
        self.last_screenshot = None;
        self.controls = Controls::default();
        Some(ToolOutput::text(format!(
            "The window in front is {reason}, so Dendri does not look at it. Ask the user to do this part themselves, or to switch to another window."
        )))
    }

    /// Takes a picture of `display`, or of the one the user just drew on, or the one under the pointer.
    fn shoot(&self, display: Option<usize>) -> Result<Screenshot, AgentError> {
        let marked = self.board.unseen_mark().map(|[x, y]| (x as i32, y as i32));
        let pointer = match marked.or(self.hand_at) {
            Some(spot) => spot,
            None => self.desktop.pointer()?,
        };
        Ok(dendri_desktop::capture(
            display,
            pointer,
            self.control.screenshot_max_edge,
        )?)
    }

    /**
        Takes screenshots of `display` until two in a row match, once the screen
        has moved on from the one taken before the action. An action that
        changes nothing therefore waits the whole `settle_ms` before saying so.
    */
    fn settled_shot(&self, display: usize, started: Instant) -> Result<Screenshot, AgentError> {
        let longest = Duration::from_millis(u64::from(self.control.settle_ms));
        thread::sleep(FIRST_GLANCE.min(longest));
        let mut shot = self.shoot(Some(display))?;
        while started.elapsed() < longest && !self.run.is_cancelled() {
            thread::sleep(BETWEEN_GLANCES);
            let next = self.shoot(Some(display))?;
            let still = change::compare(&shot.image, &next.image).is_still();
            let moved_on = self
                .last_screenshot
                .as_ref()
                .is_none_or(|before| !change::compare(&before.image, &next.image).is_still());
            shot = next;
            if still && moved_on {
                break;
            }
        }
        Ok(shot)
    }

    /** The picture of `shot` with what the user drew on that display painted in,
    or nothing when they drew nothing there. When Dendri's windows are left in
    screenshots, the drawings already are. */
    fn with_marks(&self, shot: &Screenshot) -> Option<RgbaImage> {
        if dendri_desktop::own_windows_shown_in_captures() {
            return None;
        }
        let drawn = self.board.users_marks();
        if drawn.is_empty() {
            return None;
        }
        let mut picture = shot.image.clone();
        let view = marks::View {
            corner: [shot.display.x as f32, shot.display.y as f32],
            ratio: shot.ratio,
        };
        marks::paint(&mut picture, drawn.iter().map(AsRef::as_ref), view);
        Some(picture)
    }

    /// Remembers `shot` and turns it into what the model sees, whole or only the part in `change`.
    fn present(
        &mut self,
        shot: Screenshot,
        change: Option<Change>,
        started: Instant,
        captured: Duration,
    ) -> Result<ToolOutput, AgentError> {
        let format = self.control.image_format;
        let (width, height) = shot.image.dimensions();
        // Only what is sent has the user's drawings in it, so they never count as the screen changing.
        let marked = self.with_marks(&shot);
        let picture = marked.as_ref().unwrap_or(&shot.image);
        let mut text = String::new();
        let image = match change {
            Some(change) if change.is_still() => {
                text.push_str(&format!(
                    "Nothing on the screen changed within {} ms of this action, so it may not have worked, or the app may still be busy. Look again or try another way.",
                    self.control.settle_ms
                ));
                None
            }
            Some(Change {
                area: Some(area),
                share,
                ..
            }) if self.control.send_changes_only && share <= PART_SHARE => {
                let part = area.padded(PART_PAD, width, height);
                text.push_str(&format!(
                    "Only part of the screen changed, so the image shows just that part: the area from ({}, {}) to ({}, {}) of the full {width}x{height} screenshot. A point at (a, b) in this image is at ({} + a, {} + b) on the screenshot, which is what positions and clicks use.",
                    part.x,
                    part.y,
                    part.x + part.width,
                    part.y + part.height,
                    part.x,
                    part.y,
                ));
                Some(dendri_desktop::encode(
                    &change::crop(picture, part),
                    format,
                    self.control.jpeg_quality,
                )?)
            }
            _ => {
                text.push_str(&format!(
                    "Screenshot of display {} ({}), {width}x{height} pixels.",
                    shot.display.index, shot.display.name,
                ));
                Some(dendri_desktop::encode(
                    picture,
                    format,
                    self.control.jpeg_quality,
                )?)
            }
        };
        let encoded = started.elapsed();
        let pointer = match self.hand_at {
            Some(hand) => hand,
            None => self.desktop.pointer()?,
        };
        let whose = if self.hand_at.is_some() {
            "Your pointer"
        } else {
            "The user's pointer"
        };
        if let Some((x, y)) = shot.from_screen(pointer.0, pointer.1) {
            text.push_str(&format!(" {whose} is at ({}, {}).", x.round(), y.round()));
        }
        self.controls = self.reach.controls(
            ScreenRect::from(&shot.display),
            self.control.controls_listed,
        );
        text.push_str(&controls_text(&self.controls, &shot));
        for (by, heading) in [
            (
                Author::Dendri,
                "Drawn on the user's screen, not in the picture",
            ),
            (
                Author::User,
                "Drawn by the user to show you something, and in the picture",
            ),
        ] {
            let place = |x, y| shot.from_screen(x as i32, y as i32);
            let drawn = self.board.describe(Instant::now(), by, place);
            if !drawn.is_empty() {
                text.push_str(&format!("\n{heading}:\n{drawn}"));
            }
        }
        if image.is_some() {
            self.board.marks_seen();
        }
        tracing::info!(
            capture_ms = captured.as_millis(),
            encode_ms = (encoded - captured).as_millis(),
            controls_ms = (started.elapsed() - encoded).as_millis(),
            controls = self.controls.list.len(),
            sent = image.as_ref().map_or(0, Vec::len),
            "looked at the screen"
        );
        self.glimpse = Some(glimpse(picture, self.control.live_view_edge));
        self.last_screenshot = Some(shot);
        Ok(ToolOutput {
            text,
            image: image.map(|bytes| (bytes, format.mime())),
            settled: false,
        })
    }

    /// Control `number` from the last list, counted from 1.
    pub fn listed(&self, number: u64) -> Result<&Control, AgentError> {
        usize::try_from(number)
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(|index| self.controls.list.get(index))
            .ok_or_else(|| AgentError::BadArguments {
                tool: CONTROL.to_owned(),
                detail: format!(
                    "there is no control {number} in the last list; take a screenshot for a fresh one"
                ),
            })
    }

    /// The listed control a call names with `control`, if it names one.
    pub fn control_arg(&self, args: &Value) -> Result<Option<Control>, AgentError> {
        args.get(CONTROL)
            .and_then(Value::as_u64)
            .map(|number| self.listed(number).cloned())
            .transpose()
    }

    /// Moves Dendri's own pointer and lets the app there see it hover. The user's pointer stays put.
    pub fn point_at(&mut self, at: (i32, i32)) {
        self.hand_at = Some(at);
        let ways = self.ways_at(at);
        self.reach.hover(at, ways);
    }

    /**
        Does something at `at` without the user's pointer where the app allows,
        and otherwise with the real pointer for a moment. `reach` tries the ways
        the app takes; `by_hand` does the same with real input. Says in plain
        words how it went, for the model.
    */
    pub fn act_at(
        &mut self,
        at: (i32, i32),
        real_pointer: bool,
        reach: impl FnOnce(&Reach, Ways) -> Option<Route>,
        by_hand: impl FnOnce(&mut Desktop, bool) -> Result<(), DesktopError>,
    ) -> Result<&'static str, AgentError> {
        self.hand_at = Some(at);
        let window = self.reach.window_at(at);
        let ways = self.ways_for(window.as_ref());
        if !real_pointer && ways.any() {
            if let Some(route) = reach(&self.reach, ways) {
                return Ok(match route {
                    Route::Automation(_) => "through the control itself",
                    Route::Messages => "by sending the click to its window",
                });
            }
        }
        self.borrow_pointer(window.as_ref(), &[at], by_hand)?;
        Ok("with the real pointer, which then went back where it was")
    }

    /// The ways the app at a point takes input without the real pointer.
    pub fn ways_at(&self, at: (i32, i32)) -> Ways {
        self.ways_for(self.reach.window_at(at).as_ref())
    }

    /// The ways an app takes input, from the user's lists.
    fn ways_for(&self, window: Option<&WindowAt>) -> Ways {
        let Some(window) = window else {
            return Ways::ALL;
        };
        if window.matches(&self.control.real_input_apps) {
            return Ways::NONE;
        }
        if window.matches(&self.control.automation_only_apps)
            || window.matches(AUTOMATION_ONLY_APPS)
        {
            return Ways {
                automation: true,
                messages: false,
            };
        }
        Ways::ALL
    }

    /**
        Uses the real pointer for one action that touches `touches` and ends at
        the last of them, then puts it back where the user left it. If the user
        moves it away meanwhile, it stays with them and the run stops.
    */
    pub fn borrow_pointer(
        &mut self,
        window: Option<&WindowAt>,
        touches: &[(i32, i32)],
        by_hand: impl FnOnce(&mut Desktop, bool) -> Result<(), DesktopError>,
    ) -> Result<(), AgentError> {
        let app = window
            .map(|window| window.program.as_str())
            .filter(|program| !program.is_empty())
            .unwrap_or("This app")
            .to_owned();
        if !self.control.borrow_real_pointer {
            return Err(AgentError::NeedsRealPointer { app });
        }
        let Some(&ends_at) = touches.last() else {
            return Ok(());
        };
        // A real click on Dendri's own window would land on Dendri, so it steps aside.
        let covered = touches
            .iter()
            .any(|&(x, y)| dendri_desktop::own_window_at(x, y));
        let _aside = covered.then(HiddenOwnWindows::hide);
        // The user's mouse watch must not take Dendri's own moves for theirs.
        let _borrowed = dendri_desktop::mouse_watch::Borrowed::start();
        let home = self.desktop.pointer()?;
        let reason = self.borrow_reason(window, &app);
        self.notices.push(format!(
            "Using your pointer for a moment: {reason}. It goes back where it was."
        ));
        let acted = by_hand(&mut self.desktop, self.control.glide_pointer);
        let now = self.desktop.pointer()?;
        let limit = self.control.take_back_distance;
        if limit > 0 && moved_beyond(ends_at, now, limit) {
            return Err(AgentError::UserTookOver);
        }
        self.desktop.move_to(home.0, home.1, false)?;
        acted.map_err(AgentError::from)
    }

    /** Why the window the user works in is off limits, when the privacy shield
    is on and it is a private browser window or a password manager. */
    pub fn private_in_front(&self) -> Option<&'static str> {
        if !self.control.privacy_shield {
            return None;
        }
        let (program, title) = dendri_desktop::system::front_window()?;
        dendri_desktop::system::private_window(&program, &title)
    }

    /** Refuses typing into a password box, at `at` or wherever the keyboard is,
    while the privacy shield is on. */
    pub fn refuse_password(&self, at: Option<(i32, i32)>) -> Result<(), AgentError> {
        if self.control.privacy_shield && self.reach.is_password(at) {
            return Err(AgentError::Private(
                "that box is a password field, and Dendri never types passwords; the user enters it".to_owned(),
            ));
        }
        Ok(())
    }

    /// Why the real pointer is needed, in words for the user.
    fn borrow_reason(&self, window: Option<&WindowAt>, app: &str) -> String {
        if !self.reach.available() {
            return "this system has no other way to act on apps yet".to_owned();
        }
        if self.ways_for(window).any() {
            format!("{app} needs real mouse input for this")
        } else {
            format!("{app} only takes real mouse input")
        }
    }
}

/** The controls under a screenshot as numbered lines, with where each one's
middle is in the screenshot, for the model to act on by number. */
fn controls_text(controls: &Controls, shot: &Screenshot) -> String {
    let lines: Vec<String> = controls
        .list
        .iter()
        .enumerate()
        .filter_map(|(index, control)| {
            let (x, y) = control.center();
            let (x, y) = shot.from_screen(x, y)?;
            let name = if control.name.is_empty() {
                String::new()
            } else {
                format!(" \"{}\"", short_name(&control.name))
            };
            let greyed = if control.enabled { "" } else { ", greyed out" };
            Some(format!(
                "{} {}{name} at ({}, {}){greyed}",
                index + 1,
                control.role,
                x.round(),
                y.round()
            ))
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "\nControls in \"{}\", by number. To act on a listed control, pass its number as `{CONTROL}` instead of x and y: the action lands exactly on it.\n{}",
        short_name(&controls.window),
        lines.join("\n")
    );
    if controls.left_out > 0 {
        text.push_str(&format!("\n({} more not listed.)", controls.left_out));
    }
    text
}

/// A name cut to a readable length, so one long label cannot crowd the list.
fn short_name(name: &str) -> String {
    const LONGEST: usize = 80;
    if name.chars().count() <= LONGEST {
        return name.to_owned();
    }
    let cut: String = name.chars().take(LONGEST).collect();
    format!("{cut}\u{2026}")
}

/// Shrinks a screenshot for the live view, keeping its shape.
fn glimpse(picture: &RgbaImage, edge: u32) -> Glimpse {
    let (width, height) = picture.dimensions();
    let longest = width.max(height).max(1);
    let scale = (edge.max(1) as f32 / longest as f32).min(1.0);
    let small_width = ((width as f32 * scale).round() as u32).max(1);
    let small_height = ((height as f32 * scale).round() as u32).max(1);
    let small = image::imageops::thumbnail(picture, small_width, small_height);
    Glimpse {
        width: small.width(),
        height: small.height(),
        rgba: Arc::from(small.into_raw()),
    }
}

/// One tool the model can call. Each lives in its own file under `tools/`.
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
    /// JSON Schema of the arguments.
    pub schema: fn() -> Value,
    /// One line for permission prompts and the activity list.
    pub summarize: fn(&Value) -> String,
    /// Where the call lands on screen, shown to the user before and while it runs.
    pub mark: Option<Locate>,
    pub run: fn(&mut ToolContext, &Value) -> Result<ToolOutput, AgentError>,
}

impl ToolSpec {
    /** The arguments schema the model sees. Acting tools also take an `intent`,
    so the user can follow along in Dendri's own words. */
    pub fn input_schema(&self) -> Value {
        let mut schema = (self.schema)();
        if !self.kind.changes_things() {
            return schema;
        }
        if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
            properties.insert(
                INTENT.to_owned(),
                json!({
                    "type": "string",
                    "description": "What you are doing and why, in a few plain words the user reads live, such as \"Opening the Start menu to find Notepad\"."
                }),
            );
        }
        schema
    }
}

/// The model's reason for a call, when it gave one.
pub fn intent(args: &Value) -> Option<String> {
    args.get(INTENT)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Reads a required number argument.
pub fn number(tool: &str, args: &Value, key: &str) -> Result<f64, AgentError> {
    args.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| AgentError::BadArguments {
            tool: tool.to_owned(),
            detail: format!("`{key}` must be a number"),
        })
}

/// Reads a required string argument.
pub fn string<'a>(tool: &str, args: &'a Value, key: &str) -> Result<&'a str, AgentError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| AgentError::BadArguments {
            tool: tool.to_owned(),
            detail: format!("`{key}` must be text"),
        })
}

/// Reads an optional integer argument with a default.
pub fn integer_or(args: &Value, key: &str, default: i64) -> i64 {
    args.get(key).and_then(Value::as_i64).unwrap_or(default)
}

/// Short form of a number for summaries.
pub fn short(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_f64)
        .map_or_else(|| "?".to_owned(), |number| format!("{}", number.round()))
}

/// The argument that names a control from the last screenshot's list instead of a point.
pub const CONTROL: &str = "control";

/// The schema entry for `control`, shared by the tools that act at a point.
pub fn control_schema() -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "description": "The number of a control in the last screenshot's list. Use it instead of x and y whenever the control is listed: the action lands exactly on the control."
    })
}

/// Where a call acts, for summaries: the control's number or the point.
pub fn place(args: &Value) -> String {
    match args.get(CONTROL).and_then(Value::as_u64) {
        Some(number) => tr!("control {}", number),
        None => format!("({}, {})", short(args.get("x")), short(args.get("y"))),
    }
}

/// The argument that asks for the user's real pointer, for a call that had no effect.
pub const REAL_POINTER: &str = "real_pointer";

/// Whether the model asked to use the real pointer for this call.
pub fn wants_real_pointer(args: &Value) -> bool {
    args.get(REAL_POINTER)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The schema entry for `real_pointer`, shared by the tools that take it.
pub fn real_pointer_schema() -> Value {
    json!({
        "type": "boolean",
        "description": "Leave out at first: Dendri acts without the user's pointer. Set true only to retry a call that had no effect, which then uses the user's real pointer for a moment and puts it back."
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_jitter_is_not_a_takeover() {
        assert!(!moved_beyond((100, 100), (110, 105), 24));
        assert!(moved_beyond((100, 100), (140, 100), 24));
    }

    #[test]
    fn controls_are_listed_where_they_are_in_the_screenshot() {
        use dendri_desktop::controls::Handle;
        use dendri_desktop::DisplayInfo;
        let shot = Screenshot {
            image: image::RgbaImage::new(960, 540),
            display: DisplayInfo {
                index: 0,
                name: "Main".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
                primary: true,
            },
            ratio: 2.0,
        };
        let control = |role, name: &str, x, enabled| Control {
            role,
            name: name.into(),
            rect: ScreenRect {
                x,
                y: 100,
                width: 100,
                height: 40,
            },
            enabled,
            handle: Handle::default(),
        };
        let controls = Controls {
            window: "Untitled - Notepad".into(),
            list: vec![
                control("button", "Save", 100, true),
                control("text box", "", 400, false),
                control("link", "Elsewhere", 5_000, true),
            ],
            left_out: 4,
        };
        let text = controls_text(&controls, &shot);
        assert!(text.contains("Controls in \"Untitled - Notepad\""));
        assert!(text.contains("\n1 button \"Save\" at (75, 60)\n"));
        assert!(text.contains("\n2 text box at (225, 60), greyed out"));
        assert!(
            !text.contains("Elsewhere"),
            "a control off this display is left out"
        );
        assert!(text.ends_with("(4 more not listed.)"));
        assert_eq!(controls_text(&Controls::default(), &shot), "");
    }

    #[test]
    fn summaries_name_the_control_or_the_point() {
        assert_eq!(place(&json!({ CONTROL: 7 })), "control 7");
        assert_eq!(place(&json!({ "x": 10.4, "y": 20 })), "(10, 20)");
    }

    #[test]
    fn the_real_pointer_is_used_only_when_asked() {
        assert!(!wants_real_pointer(&json!({})));
        assert!(!wants_real_pointer(&json!({ REAL_POINTER: false })));
        assert!(wants_real_pointer(&json!({ REAL_POINTER: true })));
    }
}
