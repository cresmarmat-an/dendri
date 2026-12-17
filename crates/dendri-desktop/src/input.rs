use std::thread::sleep;
use std::time::Duration;

use enigo::{Axis, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};
pub use enigo::{Button, Key};

use crate::DesktopError;

/// Steps used to glide the pointer, so apps that track hover see the move.
const GLIDE_STEPS: u32 = 12;
const GLIDE_STEP_DELAY: Duration = Duration::from_millis(6);
/// Pause between the clicks of a double or triple click.
const MULTI_CLICK_GAP: Duration = Duration::from_millis(45);

fn fail(error: impl std::fmt::Display) -> DesktopError {
    DesktopError::Input(error.to_string())
}

/// Synthetic mouse and keyboard input, in physical screen pixels.
pub struct Desktop {
    enigo: Enigo,
}

impl Desktop {
    pub fn new() -> Result<Self, DesktopError> {
        Ok(Self {
            enigo: Enigo::new(&Settings::default()).map_err(fail)?,
        })
    }

    pub fn pointer(&self) -> Result<(i32, i32), DesktopError> {
        self.enigo.location().map_err(fail)
    }

    /// Moves the pointer to a point, gliding when `glide` is set.
    pub fn move_to(&mut self, x: i32, y: i32, glide: bool) -> Result<(), DesktopError> {
        if glide {
            let (start_x, start_y) = self.pointer()?;
            for step in 1..GLIDE_STEPS {
                let t = step as f32 / GLIDE_STEPS as f32;
                let eased = t * t * (3.0 - 2.0 * t);
                let point_x = start_x + ((x - start_x) as f32 * eased).round() as i32;
                let point_y = start_y + ((y - start_y) as f32 * eased).round() as i32;
                self.enigo
                    .move_mouse(point_x, point_y, Coordinate::Abs)
                    .map_err(fail)?;
                sleep(GLIDE_STEP_DELAY);
            }
        }
        self.enigo.move_mouse(x, y, Coordinate::Abs).map_err(fail)
    }

    pub fn click(&mut self, button: Button, count: u32) -> Result<(), DesktopError> {
        for index in 0..count.clamp(1, 3) {
            if index > 0 {
                sleep(MULTI_CLICK_GAP);
            }
            self.enigo.button(button, Direction::Click).map_err(fail)?;
        }
        Ok(())
    }

    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32)) -> Result<(), DesktopError> {
        self.move_to(from.0, from.1, true)?;
        self.enigo
            .button(Button::Left, Direction::Press)
            .map_err(fail)?;
        let moved = self.move_to(to.0, to.1, true);
        let released = self
            .enigo
            .button(Button::Left, Direction::Release)
            .map_err(fail);
        moved.and(released)
    }

    /// Scrolls by notches; positive `vertical` scrolls down, positive `horizontal` right.
    pub fn scroll(&mut self, vertical: i32, horizontal: i32) -> Result<(), DesktopError> {
        if vertical != 0 {
            self.enigo.scroll(vertical, Axis::Vertical).map_err(fail)?;
        }
        if horizontal != 0 {
            self.enigo
                .scroll(horizontal, Axis::Horizontal)
                .map_err(fail)?;
        }
        Ok(())
    }

    pub fn type_text(&mut self, text: &str) -> Result<(), DesktopError> {
        self.enigo.text(text).map_err(fail)
    }

    /// Holds every key in order, then releases them in reverse, like a shortcut.
    pub fn press_combo(&mut self, keys: &[Key]) -> Result<(), DesktopError> {
        let mut held = Vec::with_capacity(keys.len());
        let mut result = Ok(());
        for key in keys {
            if let Err(error) = self.enigo.key(*key, Direction::Press) {
                result = Err(fail(error));
                break;
            }
            held.push(*key);
        }
        for key in held.into_iter().rev() {
            if let Err(error) = self.enigo.key(key, Direction::Release) {
                result = result.and(Err(fail(error)));
            }
        }
        result
    }
}
