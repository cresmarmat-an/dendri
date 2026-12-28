//! Pictures from the user's computer, opened to be shown on the screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, Limits};

/// Largest picture file opened, in bytes.
const LARGEST_FILE: u64 = 60 * 1024 * 1024;
/// Largest side of a picture before it is scaled down, in pixels.
const LARGEST_SIDE: u32 = 20_000;
/// Most memory a picture may take while it is opened, in bytes.
const MOST_MEMORY: u64 = 512 * 1024 * 1024;
/// Folders in the user's home looked in when only a file's name is given.
const USUAL_FOLDERS: &[&str] = &[
    "Pictures",
    "Desktop",
    "Downloads",
    "Documents",
    "OneDrive/Pictures",
    "OneDrive/Desktop",
];

/// A picture ready to draw, as straight RGBA rows from the top left.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Picture {
    /// One flat color, for tests and samples.
    pub fn solid(width: u32, height: u32, color: [u8; 4]) -> Self {
        let pixels = color.repeat(width as usize * height as usize);
        Self {
            width,
            height,
            rgba: Arc::from(pixels),
        }
    }
}

impl From<image::RgbaImage> for Picture {
    fn from(pixels: image::RgbaImage) -> Self {
        Self {
            width: pixels.width(),
            height: pixels.height(),
            rgba: Arc::from(pixels.into_raw()),
        }
    }
}

/** Opens the picture at `given`, a full path, a path from the home folder or
only a file name, scaled down so its longest side is at most `longest`
pixels. The error is in words for the model and the user. */
pub fn open(given: &str, longest: u32) -> Result<Picture, String> {
    let path = find(given, dendri_core::home_dir().as_deref())?;
    let about = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let size = std::fs::metadata(&path)
        .map_err(|error| about(&error))?
        .len();
    if size > LARGEST_FILE {
        return Err(about(&"the file is too large to show"));
    }
    let mut reader = ImageReader::open(&path)
        .map_err(|error| about(&error))?
        .with_guessed_format()
        .map_err(|error| about(&error))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let picture = reader.decode().map_err(|error| about(&error))?;
    Ok(scaled(picture, longest.max(1)))
}

fn scaled(picture: DynamicImage, longest: u32) -> Picture {
    let picture = if picture.width().max(picture.height()) > longest {
        picture.resize(longest, longest, FilterType::Triangle)
    } else {
        picture
    };
    Picture::from(picture.into_rgba8())
}

/** Finds the file a request names. Only files on this computer count: a web
address or a network share would reach another machine without the user
asking for that. */
fn find(given: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let given = given.trim().trim_matches('"');
    if given.is_empty() {
        return Err("give the picture's file path".to_owned());
    }
    if given.contains("://") || given.starts_with("\\\\") || given.starts_with("//") {
        return Err(format!(
            "{given} is not a file on this computer; only local pictures can be shown"
        ));
    }
    let path = PathBuf::from(given);
    if path.is_absolute() {
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!("there is no file at {given}"))
        };
    }
    let Some(home) = home else {
        return Err(format!("give the full path of {given}"));
    };
    let from_home = given
        .strip_prefix("~/")
        .or_else(|| given.strip_prefix("~\\"))
        .unwrap_or(given);
    std::iter::once(home.join(from_home))
        .chain(
            USUAL_FOLDERS
                .iter()
                .map(|folder| home.join(folder).join(from_home)),
        )
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            format!("no picture called {given} in the home, Pictures, Desktop, Downloads or Documents folder; give its full path")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("dendri-picture-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("Pictures")).expect("the test folder can be made");
        folder
    }

    #[test]
    fn a_large_picture_is_scaled_down_and_keeps_its_shape() {
        let home = folder("scale");
        let file = home.join("wide.png");
        image::RgbaImage::from_pixel(400, 100, image::Rgba([9, 8, 7, 255]))
            .save(&file)
            .expect("the test picture is written");
        let picture = open(&file.display().to_string(), 200).expect("it opens");
        assert_eq!((picture.width, picture.height), (200, 50));
        assert_eq!(picture.rgba.len(), 200 * 50 * 4);
        assert_eq!(&picture.rgba[..4], &[9, 8, 7, 255]);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_bare_name_is_found_in_the_usual_folders() {
        let home = folder("find");
        let file = home.join("Pictures").join("cat.png");
        std::fs::write(&file, b"x").expect("the test file is written");
        assert_eq!(find("cat.png", Some(&home)), Ok(file.clone()));
        assert_eq!(find("~/Pictures/cat.png", Some(&home)), Ok(file));
        assert!(find("dog.png", Some(&home)).is_err());
        assert!(find("cat.png", None).is_err());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn other_machines_are_never_reached() {
        for given in [
            "https://example.com/a.png",
            "\\\\server\\share\\a.png",
            "//server/a.png",
        ] {
            let refused = find(given, None).expect_err(given);
            assert!(refused.contains("only local pictures"), "{refused}");
        }
        assert!(find("  ", None).is_err());
    }

    #[test]
    fn a_file_that_is_not_a_picture_says_so() {
        let home = folder("notes");
        let file = home.join("notes.txt");
        std::fs::write(&file, b"hello").expect("the test file is written");
        let refused = open(&file.display().to_string(), 100).expect_err("text is not a picture");
        assert!(refused.contains("notes.txt"));
        let _ = std::fs::remove_dir_all(home);
    }
}
