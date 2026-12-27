/*!
    The words inside Word, Excel and PowerPoint files. Each is a zip of XML
    parts; only the parts with text are read, and layout is left behind.
*/

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use zip::ZipArchive;

use crate::AgentError;

/// Most of one part that is unpacked, so a small file cannot unpack into more than memory holds.
const LARGEST_PART: u64 = 64 * 1024 * 1024;

fn damaged(error: impl std::fmt::Display) -> AgentError {
    AgentError::File(format!("the document cannot be read: {error}"))
}

/// An open document.
struct Package(ZipArchive<File>);

impl Package {
    fn open(path: &Path) -> Result<Self, AgentError> {
        Ok(Self(ZipArchive::new(File::open(path)?).map_err(damaged)?))
    }

    /// One part's XML, or nothing when the document has no such part.
    fn part(&mut self, name: &str) -> Result<Option<String>, AgentError> {
        let part = match self.0.by_name(name) {
            Ok(part) => part,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(error) => return Err(damaged(error)),
        };
        let mut xml = String::new();
        part.take(LARGEST_PART)
            .read_to_string(&mut xml)
            .map_err(damaged)?;
        Ok(Some(xml))
    }

    /// Parts named `before`, a number and `.xml`, in number order.
    fn numbered(&self, before: &str) -> Vec<String> {
        let mut found: Vec<(u32, String)> = self
            .0
            .file_names()
            .filter_map(|name| {
                let name = name.ok()?;
                let number = name.strip_prefix(before)?.strip_suffix(".xml")?;
                Some((number.parse().ok()?, name.into_owned()))
            })
            .collect();
        found.sort();
        found.into_iter().map(|(_, name)| name).collect()
    }
}

/// Calls `see` with every piece of XML in order.
fn walk(xml: &str, mut see: impl FnMut(Event<'_>)) -> Result<(), AgentError> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event().map_err(damaged)? {
            Event::Eof => return Ok(()),
            event => see(event),
        }
    }
}

/// The text of a text or reference event, with `&amp;` and the like made out.
fn words(event: &Event<'_>) -> Option<String> {
    match event {
        Event::Text(text) => text.decode().ok().map(|text| text.into_owned()),
        Event::GeneralRef(reference) => {
            if let Ok(Some(character)) = reference.resolve_char_ref() {
                return Some(character.to_string());
            }
            let name = reference.decode().ok()?;
            quick_xml::escape::resolve_predefined_entity(&name).map(str::to_owned)
        }
        _ => None,
    }
}

fn attribute(element: &BytesStart<'_>, name: &str) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == name.as_bytes())
        .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned())
}

/** Text of `text` elements, with a line for each `line` element, a tab for
each `tab` and a break for each `break_line`. */
struct Marks {
    text: &'static [u8],
    line: &'static [u8],
    tab: &'static [u8],
    break_line: &'static [u8],
}

const WORD: Marks = Marks {
    text: b"w:t",
    line: b"w:p",
    tab: b"w:tab",
    break_line: b"w:br",
};
const SLIDE: Marks = Marks {
    text: b"a:t",
    line: b"a:p",
    tab: b"a:tab",
    break_line: b"a:br",
};

fn lines(xml: &str, marks: &Marks) -> Result<String, AgentError> {
    let mut text = String::new();
    let mut inside = false;
    walk(xml, |event| match &event {
        Event::Start(element) if element.name().as_ref() == marks.text => inside = true,
        Event::End(element) if element.name().as_ref() == marks.text => inside = false,
        Event::End(element) if element.name().as_ref() == marks.line => text.push('\n'),
        Event::Start(element) | Event::Empty(element) => {
            let name = element.name();
            if name.as_ref() == marks.tab {
                text.push('\t');
            } else if name.as_ref() == marks.break_line {
                text.push('\n');
            }
        }
        event if inside => text.push_str(&words(event).unwrap_or_default()),
        _ => {}
    })?;
    Ok(text)
}

/// The words of a Word document, a line for each paragraph.
pub fn word(path: &Path) -> Result<String, AgentError> {
    let mut package = Package::open(path)?;
    let xml = package
        .part("word/document.xml")?
        .ok_or_else(|| damaged("it has no text part"))?;
    lines(&xml, &WORD)
}

/// The words on each slide of a presentation.
pub fn powerpoint(path: &Path) -> Result<String, AgentError> {
    let mut package = Package::open(path)?;
    let slides = package.numbered("ppt/slides/slide");
    if slides.is_empty() {
        return Err(damaged("it has no slides"));
    }
    let mut text = String::new();
    for (index, slide) in slides.iter().enumerate() {
        let xml = package.part(slide)?.unwrap_or_default();
        text.push_str(&format!(
            "Slide {}:\n{}\n",
            index + 1,
            lines(&xml, &SLIDE)?.trim()
        ));
    }
    Ok(text)
}

/// The cells of each sheet of a workbook, a line for each row and a tab between cells.
pub fn excel(path: &Path) -> Result<String, AgentError> {
    let mut package = Package::open(path)?;
    let shared = match package.part("xl/sharedStrings.xml")? {
        Some(xml) => shared_strings(&xml)?,
        None => Vec::new(),
    };
    let names = match package.part("xl/workbook.xml")? {
        Some(xml) => sheet_names(&xml)?,
        None => return Err(damaged("it has no workbook part")),
    };
    let mut text = String::new();
    for (index, sheet) in package.numbered("xl/worksheets/sheet").iter().enumerate() {
        let xml = package.part(sheet)?.unwrap_or_default();
        let fallback = format!("Sheet {}", index + 1);
        let name = names.get(index).unwrap_or(&fallback);
        text.push_str(&format!("{name}:\n{}\n", rows(&xml, &shared)?));
    }
    Ok(text)
}

/// The texts cells point at by number.
fn shared_strings(xml: &str) -> Result<Vec<String>, AgentError> {
    let mut strings = Vec::new();
    let mut inside = false;
    walk(xml, |event| match &event {
        Event::Start(element) if element.name().as_ref() == b"si" => strings.push(String::new()),
        Event::Start(element) if element.name().as_ref() == b"t" => inside = true,
        Event::End(element) if element.name().as_ref() == b"t" => inside = false,
        event if inside => {
            if let (Some(last), Some(words)) = (strings.last_mut(), words(event)) {
                last.push_str(&words);
            }
        }
        _ => {}
    })?;
    Ok(strings)
}

fn sheet_names(xml: &str) -> Result<Vec<String>, AgentError> {
    let mut names = Vec::new();
    walk(xml, |event| {
        if let Event::Start(element) | Event::Empty(element) = &event {
            if element.name().as_ref() == b"sheet" {
                names.extend(attribute(element, "name"));
            }
        }
    })?;
    Ok(names)
}

fn rows(xml: &str, shared: &[String]) -> Result<String, AgentError> {
    let mut text = String::new();
    let mut row: Vec<String> = Vec::new();
    let mut value = String::new();
    let mut is_shared = false;
    let mut inside = false;
    walk(xml, |event| match &event {
        Event::Start(element) | Event::Empty(element) if element.name().as_ref() == b"c" => {
            is_shared = attribute(element, "t").as_deref() == Some("s");
            // Empty cells are left out of the file, so the gap before this one is filled.
            if let Some(column) = attribute(element, "r").and_then(|cell| column(&cell)) {
                let missing = column.saturating_sub(row.len());
                row.extend(std::iter::repeat_n(String::new(), missing));
            }
            value.clear();
            if matches!(event, Event::Empty(_)) {
                row.push(String::new());
            }
        }
        // `v` holds a value or a shared text's number, and `t` a text of the cell's own.
        Event::Start(element) if matches!(element.name().as_ref(), b"v" | b"t") => inside = true,
        Event::End(element) if matches!(element.name().as_ref(), b"v" | b"t") => inside = false,
        Event::End(element) if element.name().as_ref() == b"c" => {
            let looked_up = is_shared
                .then(|| shared.get(value.trim().parse::<usize>().ok()?).cloned())
                .flatten();
            row.push(looked_up.unwrap_or_else(|| value.clone()));
        }
        Event::End(element) if element.name().as_ref() == b"row" => {
            text.push_str(row.join("\t").trim_end());
            text.push('\n');
            row.clear();
        }
        event if inside => value.push_str(&words(event).unwrap_or_default()),
        _ => {}
    })?;
    Ok(text)
}

/// The column of a cell such as "C7", counted from 0. Excel's last is XFD, the 16,384th.
fn column(cell: &str) -> Option<usize> {
    const LAST: usize = 16_384;
    let mut number = 0_usize;
    for letter in cell.bytes().take_while(u8::is_ascii_alphabetic) {
        number = number * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1;
        if number > LAST {
            return None;
        }
    }
    number.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::path::PathBuf;

    use zip::write::SimpleFileOptions;

    use super::super::tests::Scratch;
    use super::*;

    fn package(scratch: &Scratch, name: &str, parts: &[(&str, &str)]) -> PathBuf {
        let path = scratch.0.join(name);
        let file = File::create(&path).expect("the file is made");
        let mut zip = zip::ZipWriter::new(file);
        for (part, xml) in parts {
            zip.start_file(*part, SimpleFileOptions::default())
                .expect("the part starts");
            zip.write_all(xml.as_bytes()).expect("the part is written");
        }
        zip.finish().expect("the file is finished");
        path
    }

    #[test]
    fn a_word_document_reads_as_lines() {
        let scratch = Scratch::new("word");
        let path = package(
            &scratch,
            "letter.docx",
            &[(
                "word/document.xml",
                "<w:document><w:body><w:p><w:r><w:t>Dear Ana &amp; Ben,</w:t></w:r></w:p>\
                 <w:p><w:r><w:t xml:space=\"preserve\">One </w:t></w:r><w:r><w:tab/><w:t>two</w:t><w:br/><w:t>caf&#233;</w:t></w:r></w:p>\
                 </w:body></w:document>",
            )],
        );
        assert_eq!(
            word(&path).expect("it is read"),
            "Dear Ana & Ben,\nOne \ttwo\ncaf\u{00E9}\n"
        );
    }

    #[test]
    fn a_workbook_reads_as_rows_with_its_gaps_kept() {
        let scratch = Scratch::new("excel");
        let path = package(
            &scratch,
            "budget.xlsx",
            &[
                (
                    "xl/workbook.xml",
                    "<workbook><sheets><sheet name=\"Budget\" sheetId=\"1\"/></sheets></workbook>",
                ),
                (
                    "xl/sharedStrings.xml",
                    "<sst><si><t>Item</t></si><si><r><t>Co</t></r><r><t>st</t></r></si></sst>",
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    "<worksheet><sheetData>\
                     <row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row>\
                     <row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>Rent</t></is></c><c r=\"B2\"/><c r=\"C2\"><v>5000</v></c></row>\
                     </sheetData></worksheet>",
                ),
            ],
        );
        assert_eq!(
            excel(&path).expect("it is read"),
            "Budget:\nItem\t\tCost\nRent\t\t5000\n\n"
        );
    }

    #[test]
    fn slides_read_in_order_past_the_ninth() {
        let scratch = Scratch::new("slides");
        let slide =
            |words: &str| format!("<p:sld><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:sld>");
        let (last, second, first) = (slide("ten"), slide("two"), slide("one"));
        let path = package(
            &scratch,
            "talk.pptx",
            &[
                ("ppt/slides/slide10.xml", last.as_str()),
                ("ppt/slides/slide2.xml", second.as_str()),
                ("ppt/slides/slide1.xml", first.as_str()),
                ("ppt/slides/_rels/slide1.xml.rels", "<x/>"),
            ],
        );
        assert_eq!(
            powerpoint(&path).expect("it is read"),
            "Slide 1:\none\nSlide 2:\ntwo\nSlide 3:\nten\n"
        );
    }

    #[test]
    fn a_damaged_or_empty_document_says_so() {
        let scratch = Scratch::new("damaged");
        let not_zip = scratch.file("a.docx", b"plain");
        assert!(word(&not_zip).is_err());
        let empty = package(&scratch, "b.docx", &[("other.xml", "<x/>")]);
        assert!(word(&empty).is_err());
        assert!(excel(&empty).is_err());
        assert!(powerpoint(&empty).is_err());
        let cut = package(&scratch, "c.docx", &[("word/document.xml", "<w:p></w:x>")]);
        assert!(word(&cut).is_err());
    }

    #[test]
    fn columns_count_past_z() {
        assert_eq!(column("A1"), Some(0));
        assert_eq!(column("Z9"), Some(25));
        assert_eq!(column("AA1"), Some(26));
        assert_eq!(column("XFD1"), Some(16_383));
        assert_eq!(column("ZZZZZZZZ1"), None);
        assert_eq!(column("1"), None);
    }
}
