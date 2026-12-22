/*!
    Finds what changed between two screenshots of the same display, so Dendri
    can send the model only the part that moved, tell it when an action changed
    nothing, and stop waiting as soon as the screen holds still.
*/

use image::RgbaImage;

/// Side of the square blocks the screen is compared in, in screenshot pixels.
const BLOCK: u32 = 16;
/// How far one colour channel may drift before a pixel counts as changed, so compression noise is ignored.
const CHANNEL_TOLERANCE: u8 = 24;
/// Changed blocks a still screen may still show, such as a blinking text caret.
const STILL_BLOCKS: usize = 2;

/// A rectangle in screenshot pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    /// The same rectangle grown by `pad` on every side, kept inside `width` by `height`.
    pub fn padded(self, pad: u32, width: u32, height: u32) -> Self {
        let x = self.x.saturating_sub(pad);
        let y = self.y.saturating_sub(pad);
        let right = (self.x + self.width + pad).min(width);
        let bottom = (self.y + self.height + pad).min(height);
        Self {
            x,
            y,
            width: right.saturating_sub(x),
            height: bottom.saturating_sub(y),
        }
    }

    pub fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// How two screenshots differ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    /// The smallest rectangle holding every changed block, or `None` when nothing changed.
    pub area: Option<Region>,
    /// Number of changed blocks.
    pub blocks: usize,
    /// Share of the screen the changed rectangle covers, from 0 to 1.
    pub share: f32,
}

impl Change {
    /// Whether the screen held still, allowing for a caret or a ticking clock.
    pub fn is_still(&self) -> bool {
        self.blocks <= STILL_BLOCKS
    }

    fn everything(width: u32, height: u32) -> Self {
        Self {
            area: Some(Region {
                x: 0,
                y: 0,
                width,
                height,
            }),
            blocks: usize::MAX,
            share: 1.0,
        }
    }
}

/// Compares `before` with `after`; screenshots of different sizes count as wholly changed.
pub fn compare(before: &RgbaImage, after: &RgbaImage) -> Change {
    let (width, height) = after.dimensions();
    if before.dimensions() != (width, height) || width == 0 || height == 0 {
        return Change::everything(width, height);
    }
    let columns = width.div_ceil(BLOCK) as usize;
    let rows = height.div_ceil(BLOCK) as usize;
    let mut changed = vec![false; columns * rows];
    for (x, y, pixel) in after.enumerate_pixels() {
        let block = (y / BLOCK) as usize * columns + (x / BLOCK) as usize;
        if changed[block] {
            continue;
        }
        let old = before.get_pixel(x, y);
        changed[block] = pixel
            .0
            .iter()
            .zip(old.0.iter())
            .take(3)
            .any(|(new, old)| new.abs_diff(*old) > CHANNEL_TOLERANCE);
    }
    let blocks = changed.iter().filter(|block| **block).count();
    let area = bounds(&changed, columns).map(|(left, top, right, bottom)| {
        let x = left as u32 * BLOCK;
        let y = top as u32 * BLOCK;
        Region {
            x,
            y,
            width: ((right as u32 + 1) * BLOCK).min(width) - x,
            height: ((bottom as u32 + 1) * BLOCK).min(height) - y,
        }
    });
    let share = area.map_or(0.0, |region| {
        region.area() as f32 / (u64::from(width) * u64::from(height)) as f32
    });
    Change {
        area,
        blocks,
        share,
    }
}

/// Columns and rows of the outermost changed blocks: left, top, right, bottom.
fn bounds(changed: &[bool], columns: usize) -> Option<(usize, usize, usize, usize)> {
    changed
        .iter()
        .enumerate()
        .filter(|(_, block)| **block)
        .map(|(index, _)| (index % columns, index / columns))
        .fold(None, |found, (column, row)| {
            Some(match found {
                None => (column, row, column, row),
                Some((left, top, right, bottom)) => (
                    left.min(column),
                    top.min(row),
                    right.max(column),
                    bottom.max(row),
                ),
            })
        })
}

/// The part of `image` inside `region`.
pub fn crop(image: &RgbaImage, region: Region) -> RgbaImage {
    image::imageops::crop_imm(image, region.x, region.y, region.width, region.height).to_image()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn plain(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba([200, 200, 200, 255]))
    }

    #[test]
    fn identical_screens_have_no_change() {
        let change = compare(&plain(100, 80), &plain(100, 80));
        assert_eq!(change.area, None);
        assert_eq!(change.blocks, 0);
        assert!(change.is_still());
    }

    #[test]
    fn small_noise_is_not_a_change() {
        let before = plain(64, 64);
        let mut after = plain(64, 64);
        after.put_pixel(10, 10, Rgba([210, 190, 205, 255]));
        assert_eq!(compare(&before, &after).blocks, 0);
    }

    #[test]
    fn a_changed_patch_is_found_by_its_blocks() {
        let before = plain(160, 160);
        let mut after = plain(160, 160);
        for x in 40..70 {
            for y in 90..100 {
                after.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
        let change = compare(&before, &after);
        assert_eq!(
            change.area,
            Some(Region {
                x: 32,
                y: 80,
                width: 48,
                height: 32
            })
        );
        assert_eq!(change.blocks, 6);
        assert!(!change.is_still());
        assert!(change.share < 0.1);
    }

    #[test]
    fn a_caret_blinking_still_counts_as_still() {
        let before = plain(160, 160);
        let mut after = plain(160, 160);
        for y in 20..30 {
            after.put_pixel(50, y, Rgba([0, 0, 0, 255]));
        }
        let change = compare(&before, &after);
        assert_eq!(change.blocks, 1);
        assert!(change.is_still());
    }

    #[test]
    fn screens_of_different_sizes_changed_entirely() {
        let change = compare(&plain(100, 80), &plain(120, 80));
        assert_eq!(change.share, 1.0);
        assert!(!change.is_still());
    }

    #[test]
    fn edge_blocks_stay_inside_the_image() {
        let before = plain(50, 50);
        let mut after = plain(50, 50);
        after.put_pixel(49, 49, Rgba([0, 0, 0, 255]));
        let region = compare(&before, &after).area.expect("a change");
        assert_eq!(region.x + region.width, 50);
        assert_eq!(region.y + region.height, 50);
        assert_eq!(crop(&after, region).dimensions(), (2, 2));
    }

    #[test]
    fn padding_stays_inside_the_screen() {
        let region = Region {
            x: 4,
            y: 90,
            width: 10,
            height: 10,
        };
        assert_eq!(
            region.padded(8, 100, 100),
            Region {
                x: 0,
                y: 82,
                width: 22,
                height: 18
            }
        );
    }
}
