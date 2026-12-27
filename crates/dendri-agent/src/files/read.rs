/*!
    What is in a file, for the model: text in parts, pictures and PDF pages as
    images, and the words of Word, Excel and PowerPoint files. Each kind is one
    entry in `KINDS`.
*/

use std::path::Path;

use dendri_desktop::ImageFormat;

use super::office;
use crate::AgentError;

/// Largest file read.
const LARGEST: u64 = 100 * 1024 * 1024;
/// Characters in one part of a long text.
const PART: usize = 20_000;
/// Width a PDF page is drawn at, wide enough for small print.
const PAGE_WIDTH: u32 = 1_240;

/// What one call reads.
#[derive(Debug, Default, PartialEq)]
pub struct Content {
    pub text: String,
    pub image: Option<(Vec<u8>, &'static str)>,
}

/// How to read the pictures.
#[derive(Debug, Clone, Copy)]
pub struct Pictures {
    /// Longest side sent to the model, in pixels.
    pub longest: u32,
    pub format: ImageFormat,
    pub jpeg_quality: u8,
}

/// How one kind of file is read. `part` counts from 1.
type Reader = fn(path: &Path, part: usize, pictures: Pictures) -> Result<Content, AgentError>;

/// A kind of file Dendri can read.
struct Kind {
    /// What it is, in words.
    name: &'static str,
    extensions: &'static [&'static str],
    read: Reader,
}

/// Every kind of file with a reader of its own. Any other file is read as text if it is text.
const KINDS: &[Kind] = &[
    Kind {
        name: "PDF",
        extensions: &["pdf"],
        read: pdf,
    },
    Kind {
        name: "picture",
        extensions: &["png", "jpg", "jpeg", "gif", "bmp", "webp"],
        read: picture,
    },
    Kind {
        name: "Word document",
        extensions: &["docx"],
        read: |path, part, _| part_of(&office::word(path)?, part),
    },
    Kind {
        name: "Excel workbook",
        extensions: &["xlsx", "xlsm"],
        read: |path, part, _| part_of(&office::excel(path)?, part),
    },
    Kind {
        name: "PowerPoint presentation",
        extensions: &["pptx"],
        read: |path, part, _| part_of(&office::powerpoint(path)?, part),
    },
];

/// Files that are text whatever they are called, for describing them without opening them.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "csv", "tsv", "json", "toml", "yaml", "yml", "xml", "html", "css", "js", "ts",
    "py", "rs", "lua", "luau", "java", "c", "cpp", "h", "cs", "go", "sql", "log", "ini", "srt",
];

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

fn kind(path: &Path) -> Option<&'static Kind> {
    let extension = extension(path);
    KINDS
        .iter()
        .find(|kind| kind.extensions.contains(&extension.as_str()))
}

/// What a file is, in words, from its name.
pub fn kind_of(path: &Path) -> String {
    let extension = extension(path);
    match kind(path) {
        Some(kind) => kind.name.to_owned(),
        None if TEXT_EXTENSIONS.contains(&extension.as_str()) => "text".to_owned(),
        None if extension.is_empty() => "file".to_owned(),
        None => format!("{extension} file"),
    }
}

/// Reads part `part` of the file at `path`, counted from 1.
pub fn read(path: &Path, part: usize, pictures: Pictures) -> Result<Content, AgentError> {
    let about = std::fs::metadata(path)?;
    if about.is_dir() {
        return Err(AgentError::File(format!(
            "{} is a folder; use list_folder",
            super::shown(path)
        )));
    }
    if about.len() > LARGEST {
        return Err(AgentError::File(format!(
            "{} is {}, too large to read",
            super::shown(path),
            super::size(about.len())
        )));
    }
    match kind(path) {
        Some(kind) => (kind.read)(path, part, pictures),
        None => {
            let bytes = std::fs::read(path)?;
            let text = decode(&bytes).ok_or_else(|| {
                AgentError::File(format!(
                    "{} is not a kind of file Dendri can read ({}); it can still be renamed, or opened in its app",
                    super::shown(path),
                    kind_of(path)
                ))
            })?;
            part_of(&text, part)
        }
    }
}

/// Text in the encodings Windows programs write, or nothing when it is not text.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| unit(*pair))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ if bytes.contains(&0) => None,
        // Text from before UTF-8 has one byte for each character.
        _ => Some(
            String::from_utf8(bytes.to_vec())
                .unwrap_or_else(|_| bytes.iter().map(|byte| char::from(*byte)).collect()),
        ),
    }
}

/// Part `part` of a long text, with a word on how to read the rest.
fn part_of(text: &str, part: usize) -> Result<Content, AgentError> {
    let length = text.chars().count();
    let parts = length.div_ceil(PART).max(1);
    if part == 0 || part > parts {
        return Err(AgentError::File(format!(
            "it has {parts} parts, so there is no part {part}"
        )));
    }
    let mut words: String = text.chars().skip((part - 1) * PART).take(PART).collect();
    if length == 0 {
        words = "(The file has no text in it.)".to_owned();
    } else if parts > 1 {
        words.push_str(&format!("\n(Part {part} of {parts}.)"));
    }
    Ok(Content {
        text: words,
        image: None,
    })
}

fn picture(path: &Path, part: usize, pictures: Pictures) -> Result<Content, AgentError> {
    if part != 1 {
        return Err(AgentError::File("a picture has only one part".into()));
    }
    let picture = image::open(path)
        .map_err(|error| AgentError::File(format!("the picture cannot be read: {error}")))?;
    let (width, height) = (picture.width(), picture.height());
    let longest = pictures.longest.max(1);
    let fitted = if width.max(height) > longest {
        picture.resize(longest, longest, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let bytes = dendri_desktop::encode(&fitted.to_rgba8(), pictures.format, pictures.jpeg_quality)?;
    Ok(Content {
        text: format!("The picture, {width}x{height} pixels."),
        image: Some((bytes, pictures.format.mime())),
    })
}

/// One page of a PDF as a picture; `part` is the page.
fn pdf(path: &Path, part: usize, _pictures: Pictures) -> Result<Content, AgentError> {
    let number = u32::try_from(part).unwrap_or(u32::MAX);
    let page = dendri_desktop::pdf::page(path, number, PAGE_WIDTH)?;
    let more = if number < page.of {
        ". Ask for the next page with `part`"
    } else {
        ""
    };
    Ok(Content {
        text: format!("Page {number} of {}{more}.", page.of),
        image: Some((page.png, ImageFormat::Png.mime())),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    const PICTURES: Pictures = Pictures {
        longest: 100,
        format: ImageFormat::Png,
        jpeg_quality: 80,
    };

    #[test]
    fn text_is_read_in_every_encoding_windows_writes() {
        let word = "Se\u{00F1}or";
        let mut little = vec![0xFF, 0xFE];
        little.extend(word.encode_utf16().flat_map(u16::to_le_bytes));
        let mut big = vec![0xFE, 0xFF];
        big.extend(word.encode_utf16().flat_map(u16::to_be_bytes));
        let marked = [&[0xEF, 0xBB, 0xBF], word.as_bytes()].concat();
        for bytes in [
            word.as_bytes().to_vec(),
            marked,
            little,
            big,
            b"Se\xF1or".to_vec(),
        ] {
            assert_eq!(decode(&bytes).as_deref(), Some(word), "{bytes:?}");
        }
        assert_eq!(decode(&[1, 0, 2, 0]), None);
        assert_eq!(decode(b"").as_deref(), Some(""));
    }

    #[test]
    fn long_text_comes_in_parts() {
        let scratch = Scratch::new("parts");
        let long = scratch.file("long.txt", "\u{00F1}".repeat(PART + 5).as_bytes());
        let first = read(&long, 1, PICTURES).expect("the first part is read");
        assert!(first.text.ends_with("(Part 1 of 2.)"));
        let second = read(&long, 2, PICTURES).expect("the second part is read");
        assert_eq!(
            second.text,
            "\u{00F1}\u{00F1}\u{00F1}\u{00F1}\u{00F1}\n(Part 2 of 2.)"
        );
        for missing in [0, 3] {
            assert!(read(&long, missing, PICTURES).is_err());
        }
        let empty = scratch.file("empty.txt", b"");
        let content = read(&empty, 1, PICTURES).expect("an empty file is read");
        assert_eq!(content.text, "(The file has no text in it.)");
    }

    #[test]
    fn a_picture_is_fitted_and_a_program_is_refused() {
        let scratch = Scratch::new("picture");
        let path = scratch.0.join("wide.png");
        image::RgbaImage::from_pixel(400, 100, image::Rgba([10, 20, 30, 255]))
            .save(&path)
            .expect("the picture is written");
        let content = read(&path, 1, PICTURES).expect("the picture is read");
        assert_eq!(content.text, "The picture, 400x100 pixels.");
        let (bytes, mime) = content.image.expect("it comes as an image");
        assert_eq!(mime, "image/png");
        let sent = image::load_from_memory(&bytes).expect("it is a picture");
        assert_eq!((sent.width(), sent.height()), (100, 25));

        let program = scratch.file("setup.exe", &[0x4D, 0x5A, 0, 0]);
        let refused = read(&program, 1, PICTURES).expect_err("a program is not text");
        assert!(refused.to_string().contains("exe file"), "{refused}");
        let broken = scratch.file("broken.png", b"not a picture");
        assert!(read(&broken, 1, PICTURES).is_err());
        assert!(read(&scratch.0, 1, PICTURES).is_err());
    }

    #[test]
    fn no_two_kinds_claim_the_same_file() {
        let mut all: Vec<&str> = KINDS
            .iter()
            .flat_map(|kind| kind.extensions)
            .chain(TEXT_EXTENSIONS)
            .copied()
            .collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
