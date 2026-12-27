/*!
    Pages of a PDF as pictures, drawn by Windows itself. A picture shows a
    model everything on the page, scans and tables included, with no PDF
    library in Dendri.
*/

use std::path::Path;

use crate::DesktopError;

/// A page as a PNG.
pub struct Page {
    pub png: Vec<u8>,
    /// How many pages the document has.
    pub of: u32,
}

/// Draws page `number` of the PDF at `path`, counted from 1, `width` pixels wide.
pub fn page(path: &Path, number: u32, width: u32) -> Result<Page, DesktopError> {
    let bytes = std::fs::read(path).map_err(|error| DesktopError::Document(error.to_string()))?;
    imp::page(&bytes, number, width)
}

#[cfg(windows)]
mod imp {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

    use super::Page;
    use crate::DesktopError;

    fn failed(error: windows::core::Error) -> DesktopError {
        DesktopError::Document(error.message())
    }

    pub fn page(pdf: &[u8], number: u32, width: u32) -> Result<Page, DesktopError> {
        let document = open(pdf).map_err(|_| {
            DesktopError::Document(
                "Windows could not open this PDF; it may be damaged or need a password".into(),
            )
        })?;
        let of = document.PageCount().map_err(failed)?;
        if number == 0 || number > of {
            return Err(DesktopError::Document(format!(
                "it has {of} pages, so there is no page {number}"
            )));
        }
        let png = draw(&document, number - 1, width).map_err(failed)?;
        Ok(Page { png, of })
    }

    fn open(pdf: &[u8]) -> windows::core::Result<PdfDocument> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(pdf)?;
        writer.StoreAsync()?.get()?;
        writer.FlushAsync()?.get()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        PdfDocument::LoadFromStreamAsync(&stream)?.get()
    }

    fn draw(document: &PdfDocument, index: u32, width: u32) -> windows::core::Result<Vec<u8>> {
        let page = document.GetPage(index)?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?
            .get()?;
        let length = u32::try_from(stream.Size()?).unwrap_or(u32::MAX);
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(length)?.get()?;
        let mut png = vec![0_u8; length as usize];
        reader.ReadBytes(&mut png)?;
        Ok(png)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Page;
    use crate::DesktopError;

    pub fn page(_pdf: &[u8], _number: u32, _width: u32) -> Result<Page, DesktopError> {
        Err(DesktopError::Document(
            "Dendri reads PDFs on Windows only so far".into(),
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A one-page PDF, 200 by 100 points, with a black box on its left half.
    fn half_black() -> Vec<u8> {
        let content = "0 0 0 rg 0 0 100 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << >> >>"
                .to_owned(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut places = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            places.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let table = pdf.len();
        pdf.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for place in places {
            pdf.push_str(&format!("{place:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        ));
        pdf.into_bytes()
    }

    #[test]
    fn a_page_is_drawn_and_a_page_that_is_not_there_says_so() {
        let file = std::env::temp_dir().join(format!("dendri-page-{}.pdf", std::process::id()));
        std::fs::write(&file, half_black()).expect("the PDF is written");
        let first = page(&file, 1, 400).expect("the page is drawn");
        assert_eq!(first.of, 1);
        let picture = image::load_from_memory(&first.png)
            .expect("it is a picture")
            .to_rgb8();
        assert_eq!(picture.dimensions(), (400, 200));
        assert!(picture.get_pixel(100, 100).0[0] < 40);
        assert!(picture.get_pixel(300, 100).0[0] > 215);
        for missing in [0, 2] {
            let problem = page(&file, missing, 400)
                .err()
                .expect("there is no such page");
            assert!(problem.to_string().contains("1 pages"), "{problem}");
        }
        std::fs::write(&file, b"not a PDF").expect("the file is damaged");
        assert!(page(&file, 1, 400).is_err());
        std::fs::remove_file(&file).expect("the PDF is removed");
    }
}
