use anyhow::{bail, Context, Result};
use tiny_skia::Pixmap;

const HEADER_LEN: usize = 6;
const ENTRY_LEN: usize = 16;

/// Packs PNG-encoded images into one .ico file (Windows Vista and later read PNG entries).
pub fn encode(images: &[Result<Pixmap>]) -> Result<Vec<u8>> {
    let mut encoded = Vec::with_capacity(images.len());
    for image in images {
        let pixmap = image
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error:#}"))?;
        if pixmap.width() > 256 || pixmap.height() > 256 {
            bail!("ico entries are at most 256 pixels, got {}", pixmap.width());
        }
        encoded.push((
            pixmap.width(),
            pixmap.height(),
            pixmap.encode_png().context("encoding ico entry")?,
        ));
    }
    let count = u16::try_from(encoded.len()).context("too many ico entries")?;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&[0, 0, 1, 0]);
    bytes.extend_from_slice(&count.to_le_bytes());
    let mut offset = HEADER_LEN + ENTRY_LEN * encoded.len();
    for (width, height, png) in &encoded {
        // A size of 256 is stored as 0 in the one-byte fields.
        bytes.push((*width % 256) as u8);
        bytes.push((*height % 256) as u8);
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(
            &u32::try_from(png.len())
                .context("ico entry too large")?
                .to_le_bytes(),
        );
        bytes.extend_from_slice(
            &u32::try_from(offset)
                .context("ico too large")?
                .to_le_bytes(),
        );
        offset += png.len();
    }
    encoded
        .iter()
        .for_each(|(_, _, png)| bytes.extend_from_slice(png));
    Ok(bytes)
}
