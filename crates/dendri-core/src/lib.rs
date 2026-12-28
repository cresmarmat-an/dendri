/*!
    Shared foundations for Dendri: where files live, how settings are stored,
    the design tokens every window draws with and the languages it speaks.
*/

pub mod i18n;
pub mod paths;
pub mod settings;
pub mod theme;

pub use paths::{home_dir, in_package, AppPaths};
pub use settings::{SettingsError, SettingsSection, SettingsStore};
pub use theme::{MascotColors, Rgba, Shade, Theme, ThemeError, TypeScale};
