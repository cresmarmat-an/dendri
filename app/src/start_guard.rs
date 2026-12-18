/*!
    Remembers a start that died while its renderer was coming up. A graphics
    driver that crashes inside its own code kills the process before Dendri can
    fall back, so the fallback happens on the next start instead: each start
    writes down its renderer, and only a start that presents frames clears it.
*/

use std::path::{Path, PathBuf};

use crate::ui_settings::RendererChoice;

/// File in the data folder naming the renderers whose last start never finished.
const MARKER_FILE: &str = "renderer-starting.txt";

/// Which renderer this start uses, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// `DENDRI_RENDERER` named one; it is used as is.
    Forced(RendererChoice),
    /// The saved renderer, which has not died on the way up.
    Saved(RendererChoice),
    /// The saved renderer died on the way up last time; this start uses the other one.
    Switched {
        from: RendererChoice,
        to: RendererChoice,
    },
    /// Both renderers died on the way up.
    BothFailed,
}

/// Chooses the renderer from the setting, the override and the starts that never finished.
pub fn pick(
    saved: RendererChoice,
    forced: Option<RendererChoice>,
    died: &[RendererChoice],
) -> Pick {
    if let Some(renderer) = forced {
        return Pick::Forced(renderer);
    }
    if !died.contains(&saved) {
        return Pick::Saved(saved);
    }
    let other = saved.other();
    if died.contains(&other) {
        Pick::BothFailed
    } else {
        Pick::Switched {
            from: saved,
            to: other,
        }
    }
}

/// The marker for one start; dropping it without `finished` leaves the marker in place.
pub struct StartGuard {
    path: PathBuf,
}

impl StartGuard {
    fn marker(data_dir: &Path) -> PathBuf {
        data_dir.join(MARKER_FILE)
    }

    /// Renderers whose last start never got as far as presenting frames.
    pub fn died(data_dir: &Path) -> Vec<RendererChoice> {
        let Ok(text) = std::fs::read_to_string(Self::marker(data_dir)) else {
            return Vec::new();
        };
        let mut died: Vec<RendererChoice> =
            text.lines().filter_map(RendererChoice::from_name).collect();
        died.dedup();
        died
    }

    /// Writes down that `renderer` is starting, keeping the ones that already died.
    pub fn arm(data_dir: &Path, renderer: RendererChoice, died: &[RendererChoice]) -> Self {
        let path = Self::marker(data_dir);
        let mut names: Vec<&str> = died.iter().map(|choice| choice.name()).collect();
        if !died.contains(&renderer) {
            names.push(renderer.name());
        }
        if let Err(error) = std::fs::write(&path, names.join("\n")) {
            tracing::warn!(%error, "could not note the starting renderer; a crash will not fall back");
        }
        Self { path }
    }

    /// Forgets every unfinished start: the renderer works, or its failure was handled.
    pub fn finished(self) {
        Self::clear_path(&self.path);
    }

    /// Forgets every unfinished start without a guard, for when both renderers died.
    pub fn clear(data_dir: &Path) {
        Self::clear_path(&Self::marker(data_dir));
    }

    fn clear_path(path: &Path) {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "could not clear the starting-renderer note"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RendererChoice::{Glow, Wgpu};

    #[test]
    fn a_clean_history_keeps_the_saved_renderer() {
        assert_eq!(pick(Wgpu, None, &[]), Pick::Saved(Wgpu));
        assert_eq!(pick(Glow, None, &[Wgpu]), Pick::Saved(Glow));
    }

    #[test]
    fn a_renderer_that_died_on_the_way_up_hands_over_to_the_other() {
        assert_eq!(
            pick(Wgpu, None, &[Wgpu]),
            Pick::Switched {
                from: Wgpu,
                to: Glow
            }
        );
        assert_eq!(pick(Wgpu, None, &[Wgpu, Glow]), Pick::BothFailed);
    }

    #[test]
    fn a_forced_renderer_ignores_the_history() {
        assert_eq!(pick(Glow, Some(Wgpu), &[Wgpu, Glow]), Pick::Forced(Wgpu));
    }

    #[test]
    fn the_marker_survives_a_crash_and_clears_once_finished() {
        let folder =
            std::env::temp_dir().join(format!("dendri-start-guard-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("temp folder");
        StartGuard::clear(&folder);
        assert!(StartGuard::died(&folder).is_empty());

        // A start that never finishes, as when the driver kills the process.
        drop(StartGuard::arm(&folder, Wgpu, &[]));
        assert_eq!(StartGuard::died(&folder), vec![Wgpu]);

        let guard = StartGuard::arm(&folder, Glow, &[Wgpu]);
        assert_eq!(StartGuard::died(&folder), vec![Wgpu, Glow]);
        guard.finished();
        assert!(StartGuard::died(&folder).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
