fn main() -> std::io::Result<()> {
    dendri_build::embed(&dendri_build::Embedded {
        folder: "../../assets/languages",
        extension: "toml",
        output_file: "languages.rs",
    })
}
