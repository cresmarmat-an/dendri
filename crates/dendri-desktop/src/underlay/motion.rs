// Tells a page that scrolled or was replaced from one that only changed a little.
use image::RgbaImage;

/// Side of the squares pictures are compared in, in pixels.
const BLOCK: u32 = 12;
/// How far the brightness of a block may drift and still count as the same.
const SAME: f32 = 5.0;
/// Brightness range inside a block from which it holds something, such as letters.
const TEXTURE: f32 = 18.0;
/// Share of the picture that has to change before anything is taken as a move.
const LEAST_CHANGED: f32 = 0.06;
/// Share of what was there that is gone when another page took its place.
const REPLACED: f32 = 0.6;
/// Rows that must line up after a shift, as a share of the picture's height.
const LEAST_OVERLAP: f32 = 0.35;
/// A shift explains a change when it leaves at most this share of the difference.
const EXPLAINED: f32 = 0.35;
/// Columns each row of pixels is summed up in.
const COLUMNS: usize = 12;

/** Whether `after` shows that what was in `before` moved on. A scroll counts
at once. Something else in its place counts only once the picture is `still`,
so a video or an animation keeps its drawing. */
pub fn moved_on(before: &RgbaImage, after: &RgbaImage, still: bool) -> bool {
    if before.dimensions() != after.dimensions() || before.width() < BLOCK {
        return before.dimensions() != after.dimensions();
    }
    let (old, new) = (blocks(before), blocks(after));
    let mut busy = 0_usize;
    let mut changed = 0_usize;
    for (old, new) in old.iter().zip(&new) {
        let differs = (old.mean - new.mean).abs() > SAME || (old.range - new.range).abs() > TEXTURE;
        changed += usize::from(differs);
        busy += usize::from(differs || old.range > TEXTURE);
    }
    let share = changed as f32 / old.len().max(1) as f32;
    if share < LEAST_CHANGED {
        return false;
    }
    let replaced = changed as f32 / busy.max(1) as f32 >= REPLACED;
    (still && replaced) || shifted(before, after)
}

struct Block {
    mean: f32,
    range: f32,
}

fn blocks(image: &RgbaImage) -> Vec<Block> {
    let mut found = Vec::new();
    for top in (0..image.height()).step_by(BLOCK as usize) {
        for left in (0..image.width()).step_by(BLOCK as usize) {
            let (mut sum, mut count) = (0.0, 0.0);
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for y in (top..(top + BLOCK).min(image.height())).step_by(2) {
                for x in (left..(left + BLOCK).min(image.width())).step_by(2) {
                    let light = brightness(image, x, y);
                    sum += light;
                    count += 1.0;
                    low = low.min(light);
                    high = high.max(light);
                }
            }
            found.push(Block {
                mean: sum / count,
                range: high - low,
            });
        }
    }
    found
}

fn brightness(image: &RgbaImage, x: u32, y: u32) -> f32 {
    let [red, green, blue, _] = image.get_pixel(x, y).0;
    f32::from(red) * 0.3 + f32::from(green) * 0.59 + f32::from(blue) * 0.11
}

/// Each row of pixels as the brightness of a few columns.
fn rows(image: &RgbaImage) -> Vec<[f32; COLUMNS]> {
    let width = image.width();
    (0..image.height())
        .map(|y| {
            let mut row = [0.0; COLUMNS];
            let mut counts = [0.0_f32; COLUMNS];
            for x in (0..width).step_by(3) {
                let column = (x as usize * COLUMNS / width as usize).min(COLUMNS - 1);
                row[column] += brightness(image, x, y);
                counts[column] += 1.0;
            }
            for (sum, count) in row.iter_mut().zip(counts) {
                *sum /= count.max(1.0);
            }
            row
        })
        .collect()
}

/// Whether `after` is `before` moved up or down.
fn shifted(before: &RgbaImage, after: &RgbaImage) -> bool {
    let (old, new) = (rows(before), rows(after));
    let height = old.len();
    let furthest = (height as f32 * (1.0 - LEAST_OVERLAP)) as usize;
    let difference = |down: isize| -> f32 {
        let (mut sum, mut count) = (0.0, 0.0);
        for (index, row) in old.iter().enumerate() {
            let Some(moved) = index
                .checked_add_signed(down)
                .and_then(|index| new.get(index))
            else {
                continue;
            };
            sum += row
                .iter()
                .zip(moved)
                .map(|(old, new)| (old - new).abs())
                .sum::<f32>();
            count += 1.0;
        }
        sum / f32::max(count, 1.0)
    };
    let unmoved = difference(0);
    if unmoved < 1.0 {
        return false;
    }
    let furthest = furthest as isize;
    (-furthest..=furthest)
        .filter(|down| down.abs() > 2)
        .any(|down| difference(down) <= unmoved * EXPLAINED)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::Rgba;

    const WIDTH: u32 = 360;
    const HEIGHT: u32 = 300;

    /// A page of uneven words on white, seen from `top` pixels down.
    pub fn page(top: u32) -> RgbaImage {
        RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            let line = (y + top) / 20;
            let inside = (y + top) % 20 < 11;
            // A fixed scramble decides which letters of each line are ink.
            let letter = (x / 7).wrapping_mul(2_654_435_761) ^ line.wrapping_mul(40_503);
            let reaches = line.wrapping_mul(7_919) % 200 + 140;
            let ink = inside && x < reaches && !letter.wrapping_mul(97).is_multiple_of(3);
            Rgba(if ink {
                [30, 30, 40, 255]
            } else {
                [255, 255, 255, 255]
            })
        })
    }

    fn with_box(
        mut image: RgbaImage,
        [x, y, width, height]: [u32; 4],
        color: [u8; 4],
    ) -> RgbaImage {
        for row in y..y + height {
            for column in x..x + width {
                image.put_pixel(column, row, Rgba(color));
            }
        }
        image
    }

    #[test]
    fn the_same_page_has_not_moved() {
        assert!(!moved_on(&page(0), &page(0), true));
    }

    #[test]
    fn a_scroll_counts_while_it_still_moves() {
        for by in [12, 53, 120] {
            assert!(moved_on(&page(0), &page(by), false), "down by {by}");
            assert!(moved_on(&page(400), &page(400 - by), false), "up by {by}");
        }
    }

    #[test]
    fn another_page_counts_once_it_holds_still() {
        let other = with_box(page(3_000), [0, 0, WIDTH, HEIGHT], [40, 60, 90, 255]);
        assert!(!moved_on(&page(0), &other, false));
        assert!(moved_on(&page(0), &other, true));
    }

    #[test]
    fn a_button_that_lights_up_or_a_typed_word_is_not_a_move() {
        let lit = with_box(page(0), [130, 130, 100, 30], [200, 220, 255, 255]);
        assert!(!moved_on(&page(0), &lit, true));
        let typed = with_box(page(0), [200, 60, 60, 11], [20, 20, 20, 255]);
        assert!(!moved_on(&page(0), &typed, true));
    }

    #[test]
    fn a_blank_window_has_nothing_to_scroll() {
        let blank = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([250, 250, 250, 255]));
        assert!(!moved_on(&blank, &blank, true));
        assert!(!moved_on(
            &RgbaImage::new(0, 0),
            &RgbaImage::new(0, 0),
            true
        ));
        assert!(moved_on(&blank, &RgbaImage::new(5, 5), true));
    }
}
