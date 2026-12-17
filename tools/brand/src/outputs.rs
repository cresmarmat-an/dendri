/// How an output is composed.
pub enum Art {
    /// Mascot on a rounded, shaded tile. Used where the image stands alone.
    Tile,
    /// Mascot alone on transparency, sized to fill `fill` of the shorter side.
    Mark { fill: f32 },
}

pub struct Output {
    pub path: &'static str,
    pub width: u32,
    pub height: u32,
    pub art: Art,
}

pub const ICO_PATH: &str = "assets/brand/axon.ico";
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

const fn tile(path: &'static str, size: u32) -> Output {
    Output {
        path,
        width: size,
        height: size,
        art: Art::Tile,
    }
}

const fn mark(path: &'static str, width: u32, height: u32, fill: f32) -> Output {
    Output {
        path,
        width,
        height,
        art: Art::Mark { fill },
    }
}

pub fn all() -> Vec<Output> {
    vec![
        tile("assets/brand/icon.png", 512),
        tile("packaging/msix/Assets/StoreLogo.png", 50),
        tile("packaging/msix/Assets/StoreLogo.scale-200.png", 100),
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
