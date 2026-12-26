/// One image to write. Every image is Dendri alone on transparency, with no tile behind it.
pub struct Output {
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// Share of the shorter side that Dendri's drawn art fills.
    pub fill: f32,
}

pub const ICO_PATH: &str = "assets/brand/dendri.ico";
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// Fill for square icons, where Dendri should be as large as the image allows.
pub const ICON_FILL: f32 = 0.96;

fn icon(path: impl Into<String>, size: u32) -> Output {
    Output {
        path: path.into(),
        width: size,
        height: size,
        fill: ICON_FILL,
    }
}

/** Every image to write. The MSIX logos carry the scale and target-size
qualifiers Windows picks from through the package's resources.pri, so each
size is drawn for its own pixels instead of scaled. The unplated forms are what
the taskbar and Start list show; without them Windows draws the plain icon on a
square of the accent color. */
pub fn all() -> Vec<Output> {
    let mut outputs = vec![icon("assets/brand/icon.png", 512)];
    outputs.extend(MSIX_LOGOS.iter().flat_map(|logo| logo.outputs()));
    outputs
}

/// The file name stem of each image in `packaging/msix/Assets`.
const ASSETS: &str = "packaging/msix/Assets";

/// Windows' display scales, as percent, for scale-qualified logos.
const SCALES: [u32; 5] = [100, 125, 150, 200, 400];

/// The app list and taskbar sizes Windows asks the 44x44 logo for.
const TARGET_SIZES: [u32; 15] = [16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 256];

/// The variants each target size gets: plated, unplated and unplated for light taskbars.
const TARGET_FORMS: [&str; 3] = ["", "_altform-unplated", "_altform-lightunplated"];

/// One manifest logo and how it is drawn at each of its sizes.
struct MsixLogo {
    stem: &'static str,
    width: u32,
    height: u32,
    fill: f32,
    /// Whether it also comes in the target sizes, as the 44x44 logo does.
    target_sizes: bool,
}

const MSIX_LOGOS: [MsixLogo; 5] = [
    MsixLogo {
        stem: "Square44x44Logo",
        width: 44,
        height: 44,
        fill: ICON_FILL,
        target_sizes: true,
    },
    MsixLogo {
        stem: "Square150x150Logo",
        width: 150,
        height: 150,
        fill: 0.7,
        target_sizes: false,
    },
    MsixLogo {
        stem: "Wide310x150Logo",
        width: 310,
        height: 150,
        fill: 0.72,
        target_sizes: false,
    },
    MsixLogo {
        stem: "StoreLogo",
        width: 50,
        height: 50,
        fill: ICON_FILL,
        target_sizes: false,
    },
    MsixLogo {
        stem: "SplashScreen",
        width: 620,
        height: 300,
        fill: 0.7,
        target_sizes: false,
    },
];

impl MsixLogo {
    fn outputs(&self) -> Vec<Output> {
        let mut outputs: Vec<Output> = SCALES
            .iter()
            .map(|scale| Output {
                path: format!("{ASSETS}/{}.scale-{scale}.png", self.stem),
                width: self.width * scale / 100,
                height: self.height * scale / 100,
                fill: self.fill,
            })
            .collect();
        if self.target_sizes {
            for size in TARGET_SIZES {
                for form in TARGET_FORMS {
                    outputs.push(icon(
                        format!("{ASSETS}/{}.targetsize-{size}{form}.png", self.stem),
                        size,
                    ));
                }
            }
        }
        outputs
    }
}
