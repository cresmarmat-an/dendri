/*!
    Shared foundations for Dendri: where files live, how settings are stored,
    and the design tokens every window draws with.
*/

pub mod paths;
pub mod settings;
pub mod theme;

pub use paths::{home_dir, in_package, AppPaths};
pub use settings::{SettingsError, SettingsSection, SettingsStore};
pub use theme::{MascotColors, Rgba, Theme, ThemeError};
