use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use xcap::Monitor;

use crate::shield::{
    capture_exclusion_supported, exclude_own_windows_from_capture, own_windows_shown_in_captures,
    HiddenOwnWindows,
};
use crate::{DesktopError, ScreenRect};

/// Image encoding sent to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Jpeg,
    Png,
}

impl ImageFormat {
    pub fn mime(self) -> &'static str {
        match self {
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Png => "image/png",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub primary: bool,
}

/**
    A screenshot already scaled for the model, with what is needed to map its
    pixels back to screen coordinates.
*/
pub struct Screenshot {
    pub image: RgbaImage,
    pub display: DisplayInfo,
    /// Screen pixels per screenshot pixel.
    pub ratio: f32,
}

impl Screenshot {
    /// Maps a point in screenshot pixels to physical screen pixels.
    pub fn to_screen(&self, x: f32, y: f32) -> (i32, i32) {
        let screen_x = self.display.x as f32 + x.clamp(0.0, self.image.width() as f32) * self.ratio;
        let screen_y =
            self.display.y as f32 + y.clamp(0.0, self.image.height() as f32) * self.ratio;
        (screen_x.round() as i32, screen_y.round() as i32)
    }

    /// Maps a physical screen point into screenshot pixels, if it is on this display.
    pub fn from_screen(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let local_x = (x - self.display.x) as f32 / self.ratio;
        let local_y = (y - self.display.y) as f32 / self.ratio;
        let inside = (0.0..self.image.width() as f32).contains(&local_x)
            && (0.0..self.image.height() as f32).contains(&local_y);
        inside.then_some((local_x, local_y))
    }

    pub fn encode(&self, format: ImageFormat, jpeg_quality: u8) -> Result<Vec<u8>, DesktopError> {
        encode(&self.image, format, jpeg_quality)
    }
}

/// Encodes any image the way screenshots are sent, such as the changed part of one.
pub fn encode(
    image: &RgbaImage,
    format: ImageFormat,
    jpeg_quality: u8,
) -> Result<Vec<u8>, DesktopError> {
    let mut bytes = Cursor::new(Vec::new());
    match format {
        ImageFormat::Png => image.write_to(&mut bytes, image::ImageFormat::Png)?,
        ImageFormat::Jpeg => {
            let rgb = DynamicImage::ImageRgba8(image.clone()).into_rgb8();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut bytes,
                jpeg_quality.clamp(1, 100),
            );
            encoder.encode_image(&rgb)?;
        }
    }
    Ok(bytes.into_inner())
}

fn info(index: usize, monitor: &Monitor) -> Result<DisplayInfo, DesktopError> {
    let fail = |error: xcap::XCapError| DesktopError::Capture(error.to_string());
    Ok(DisplayInfo {
        index,
        name: monitor.name().map_err(fail)?,
        x: monitor.x().map_err(fail)?,
        y: monitor.y().map_err(fail)?,
        width: monitor.width().map_err(fail)?,
        height: monitor.height().map_err(fail)?,
        scale: monitor.scale_factor().map_err(fail)?,
        primary: monitor.is_primary().map_err(fail)?,
    })
}

fn monitors() -> Result<Vec<Monitor>, DesktopError> {
    Monitor::all().map_err(|error| DesktopError::Capture(error.to_string()))
}

/// All connected displays, in the order the system reports them.
pub fn displays() -> Result<Vec<DisplayInfo>, DesktopError> {
    monitors()?
        .iter()
        .enumerate()
        .map(|(index, monitor)| info(index, monitor))
        .collect()
}

/**
    Captures one display with Dendri's windows left out, scaled so its longer
    side is at most `max_edge` pixels. `display` picks by index; `None` picks the
    display under `pointer`, falling back to the primary one.
*/
pub fn capture(
    display: Option<usize>,
    pointer: (i32, i32),
    max_edge: u32,
) -> Result<Screenshot, DesktopError> {
    let all = monitors()?;
    let chosen = match display {
        Some(index) => all
            .get(index)
            .map(|monitor| (index, monitor))
            .ok_or_else(|| {
                DesktopError::NoDisplay(format!(" with index {index}; {} connected", all.len()))
            })?,
        None => pick_default(&all, pointer)?,
    };
    let display = info(chosen.0, chosen.1)?;
    let raw = if own_windows_shown_in_captures() {
        chosen.1.capture_image()
    } else if capture_exclusion_supported() {
        exclude_own_windows_from_capture();
        chosen.1.capture_image()
    } else {
        let _hidden = HiddenOwnWindows::hide();
        chosen.1.capture_image()
    }
    .map_err(|error| DesktopError::Capture(error.to_string()))?;
    Ok(scale(raw, display, max_edge))
}

/** The part of one display inside `area`, unscaled, with Dendri's windows left
out. `None` when they cannot be, or nothing of the area is on that display. */
pub(crate) fn region(area: ScreenRect) -> Option<RgbaImage> {
    if own_windows_shown_in_captures() || !capture_exclusion_supported() {
        return None;
    }
    let all = monitors().ok()?;
    let middle = (area.x + area.width / 2, area.y + area.height / 2);
    let (index, monitor) = pick_default(&all, middle).ok()?;
    let display = info(index, monitor).ok()?;
    let (x, width) = overlap(area.x, area.width, display.x, display.width)?;
    let (y, height) = overlap(area.y, area.height, display.y, display.height)?;
    exclude_own_windows_from_capture();
    monitor
        .capture_region(x, y, width, height)
        .inspect_err(|error| tracing::debug!(%error, "could not look under a drawing"))
        .ok()
}

/// Where a stretch overlaps a display's side: its offset on the display and its length.
fn overlap(start: i32, length: i32, display_start: i32, display_length: u32) -> Option<(u32, u32)> {
    let end = start
        .saturating_add(length)
        .min(display_start.saturating_add_unsigned(display_length));
    let start = start.max(display_start);
    let offset = u32::try_from(start - display_start).ok()?;
    let length = u32::try_from(end - start)
        .ok()
        .filter(|length| *length > 0)?;
    Some((offset, length))
}

fn pick_default(all: &[Monitor], pointer: (i32, i32)) -> Result<(usize, &Monitor), DesktopError> {
    let contains = |monitor: &Monitor| -> bool {
        let (Ok(x), Ok(y), Ok(width), Ok(height)) =
            (monitor.x(), monitor.y(), monitor.width(), monitor.height())
        else {
            return false;
        };
        pointer.0 >= x
            && pointer.0 < x + width as i32
            && pointer.1 >= y
            && pointer.1 < y + height as i32
    };
    all.iter()
        .enumerate()
        .find(|(_, monitor)| contains(monitor))
        .or_else(|| {
            all.iter()
                .enumerate()
                .find(|(_, monitor)| monitor.is_primary().unwrap_or(false))
        })
        .or_else(|| all.iter().enumerate().next())
        .ok_or_else(|| DesktopError::NoDisplay(String::new()))
}

/// Scales a raw capture down so its longer edge fits `max_edge`.
fn scale(raw: RgbaImage, mut display: DisplayInfo, max_edge: u32) -> Screenshot {
    // The captured image is in physical pixels; trust it over the reported size.
    display.width = raw.width();
    display.height = raw.height();
    let longest = raw.width().max(raw.height()).max(1);
    let limit = max_edge.max(64);
    if longest <= limit {
        return Screenshot {
            image: raw,
            display,
            ratio: 1.0,
        };
    }
    let factor = limit as f32 / longest as f32;
    let width = ((raw.width() as f32 * factor).round() as u32).max(1);
    let height = ((raw.height() as f32 * factor).round() as u32).max(1);
    let image = image::imageops::resize(&raw, width, height, FilterType::Triangle);
    let ratio = raw.width() as f32 / width as f32;
    Screenshot {
        image,
        display,
        ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> DisplayInfo {
        DisplayInfo {
            index: 0,
            name: "test".into(),
            x: 100,
            y: 50,
            width: 0,
            height: 0,
            scale: 1.0,
            primary: true,
        }
    }

    #[test]
    fn large_captures_are_scaled_and_map_back() {
        let shot = scale(RgbaImage::new(3000, 2000), display(), 1500);
        assert_eq!((shot.image.width(), shot.image.height()), (1500, 1000));
        assert_eq!(shot.to_screen(750.0, 500.0), (100 + 1500, 50 + 1000));
        assert_eq!(
            shot.from_screen(100 + 1500, 50 + 1000),
            Some((750.0, 500.0))
        );
    }

    #[test]
    fn a_part_of_the_screen_is_cut_to_its_display() {
        assert_eq!(overlap(100, 50, 0, 1920), Some((100, 50)));
        assert_eq!(overlap(-40, 100, 0, 1920), Some((0, 60)));
        assert_eq!(overlap(1900, 100, 0, 1920), Some((1900, 20)));
        assert_eq!(overlap(-1900, 100, -1920, 1920), Some((20, 100)));
        assert_eq!(overlap(2000, 100, 0, 1920), None);
        assert_eq!(overlap(10, 0, 0, 1920), None);
    }

    #[test]
    fn small_captures_are_kept() {
        let shot = scale(RgbaImage::new(800, 600), display(), 1500);
        assert_eq!(shot.ratio, 1.0);
        assert_eq!(shot.to_screen(10.0, 10.0), (110, 60));
    }

    #[test]
    fn points_outside_are_clamped_or_rejected() {
        let shot = scale(RgbaImage::new(800, 600), display(), 1500);
        assert_eq!(shot.to_screen(-5.0, 9999.0), (100, 650));
        assert_eq!(shot.from_screen(0, 0), None);
    }

    #[test]
    fn both_formats_encode() {
        let shot = scale(RgbaImage::new(8, 8), display(), 1500);
        assert!(shot
            .encode(ImageFormat::Png, 80)
            .unwrap()
            .starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(shot
            .encode(ImageFormat::Jpeg, 80)
            .unwrap()
            .starts_with(&[0xFF, 0xD8]));
    }
}
