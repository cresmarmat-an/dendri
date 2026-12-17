use dendri_build::{generate, Catalog};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let catalogs = [
        Catalog {
            folder: "src/icons",
            output_file: "icons.rs",
            item_type: "crate::icon::Icon",
        },
        Catalog {
            folder: "src/pages",
            output_file: "pages.rs",
            item_type: "crate::page::Page",
        },
    ];
    for catalog in &catalogs {
        generate(catalog)?;
    }
    embed_windows_icon()
}

/**
    Puts the icon and version into the .exe. Needs the Windows resource
    compiler, so it only runs when building for Windows on Windows.
*/
fn embed_windows_icon() -> Result<(), Box<dyn std::error::Error>> {
    let targets_windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    if !(targets_windows && cfg!(windows)) {
        return Ok(());
    }
    println!("cargo:rerun-if-changed=../assets/brand/dendri.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("../assets/brand/dendri.ico");
    resource.set("ProductName", "Dendri");
    resource.set("FileDescription", "Dendri");
    resource.compile()?;
    Ok(())
}
