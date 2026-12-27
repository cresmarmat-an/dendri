/*!
    Renders Dendri's icon, the Windows .ico and the MSIX store logos from the same
    vector mascot the app draws at runtime.

    Run from the repository root: `cargo run -p dendri-brand`. Every output is listed
    in `outputs.rs`; add a line there to produce a new size.
*/

mod ico;
mod outputs;
mod raster;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dendri_core::Theme;

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    let theme = Theme::built_in(dendri_core::Shade::Light);
    for output in outputs::all() {
        let pixmap = raster::render(output.fill, output.width, output.height, &theme)?;
        write(
            &root.join(&output.path),
            &pixmap.encode_png().context("encoding png")?,
        )?;
    }
    let ico = ico::encode(
        &outputs::ICO_SIZES.map(|size| raster::render(outputs::ICON_FILL, size, size, &theme)),
    )?;
    write(&root.join(outputs::ICO_PATH), &ico)?;
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}
