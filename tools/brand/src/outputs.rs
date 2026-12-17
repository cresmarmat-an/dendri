/// One image to write. Every image is Dendri alone on transparency, with no tile behind it.
pub struct Output {
    pub path: &'static str,
    pub width: u32,
    pub height: u32,
    /// Share of the shorter side that Dendri's drawn art fills.
    pub fill: f32,
}

pub const ICO_PATH: &str = "assets/brand/dendri.ico";
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// Fill for square icons, where Dendri should be as large as the image allows.
pub const ICON_FILL: f32 = 0.96;

const fn icon(path: &'static str, size: u32) -> Output {
    mark(path, size, size, ICON_FILL)
}

const fn mark(path: &'static str, width: u32, height: u32, fill: f32) -> Output {
    Output {
        path,
        width,
        height,
        fill,
    }
}

pub fn all() -> Vec<Output> {
    vec![
        icon("assets/brand/icon.png", 512),
        icon("packaging/msix/Assets/StoreLogo.png", 50),
        icon("packaging/msix/Assets/StoreLogo.scale-200.png", 100),
        mark("packaging/msix/Assets/Square44x44Logo.png", 44, 44, 0.92),
        mark(
            "packaging/msix/Assets/Square44x44Logo.scale-200.png",
            88,
            88,
            0.92,
        ),
        mark(
            "packaging/msix/Assets/Square44x44Logo.targetsize-256_altform-unplated.png",
            256,
            256,
            0.92,
        ),
        mark(
            "packaging/msix/Assets/Square150x150Logo.png",
            150,
            150,
            0.62,
        ),
        mark(
            "packaging/msix/Assets/Square150x150Logo.scale-200.png",
            300,
            300,
            0.62,
        ),
        mark("packaging/msix/Assets/Wide310x150Logo.png", 310, 150, 0.66),
        mark(
            "packaging/msix/Assets/Wide310x150Logo.scale-200.png",
            620,
            300,
            0.66,
        ),
        mark("packaging/msix/Assets/SplashScreen.png", 620, 300, 0.7),
    ]
}
