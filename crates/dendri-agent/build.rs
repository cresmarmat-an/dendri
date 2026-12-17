use dendri_build::{generate, Catalog};

fn main() -> std::io::Result<()> {
    let catalogs = [
        Catalog {
            folder: "src/providers",
            output_file: "providers.rs",
            item_type: "crate::provider::ProviderFactory",
        },
        Catalog {
            folder: "src/api_formats",
            output_file: "api_formats.rs",
            item_type: "crate::api::ApiFormatEntry",
        },
        Catalog {
            folder: "src/tools",
            output_file: "tools.rs",
            item_type: "crate::tool::ToolSpec",
        },
    ];
    catalogs.iter().try_for_each(generate)
}
