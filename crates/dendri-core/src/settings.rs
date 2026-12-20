/*
    Settings are one TOML file split into sections. Each feature owns a section:
    it declares a serde struct with its own defaults and implements
    `SettingsSection` for it. Nothing central lists the sections, so adding a
    feature never means editing a shared settings struct.
*/

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;
use thiserror::Error;

/// A feature's slice of the settings file.
pub trait SettingsSection: Serialize + DeserializeOwned + Default {
    /// Table name in `settings.toml`. Must be unique across features.
    const KEY: &'static str;
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("could not read or write {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} is not valid TOML: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("could not encode the [{section}] settings: {source}")]
    Encode {
        section: &'static str,
        source: toml::ser::Error,
    },
}

/// The settings file, held in memory and written back on `save`.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    table: toml::Table,
    dirty: bool,
}

impl SettingsStore {
    /** Loads the file like `load`, but a file that is not valid TOML, such as
    one cut short by a power cut or a hand edit, is set aside beside it and
    Dendri starts with defaults instead of not starting at all. Returns where
    the broken file went, when one was set aside. */
    pub fn load_or_recover(path: &Path) -> Result<(Self, Option<PathBuf>), SettingsError> {
        match Self::load(path) {
            Err(SettingsError::Parse { .. }) => {
                let kept = path.with_extension("broken.toml");
                fs::rename(path, &kept).map_err(|source| SettingsError::Io {
                    path: path.to_path_buf(),
                    source,
                })?;
                let store = Self {
                    path: path.to_path_buf(),
                    table: toml::Table::new(),
                    dirty: false,
                };
                Ok((store, Some(kept)))
            }
            other => other.map(|store| (store, None)),
        }
    }

    /// Loads the file, or starts empty when it does not exist yet.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let table = match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|source| SettingsError::Parse {
                path: path.to_path_buf(),
                source,
            })?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => toml::Table::new(),
            Err(source) => {
                return Err(SettingsError::Io {
                    path: path.to_path_buf(),
                    source,
                })
            }
        };
        Ok(Self {
            path: path.to_path_buf(),
            table,
            dirty: false,
        })
    }

    /** Reads a section. Missing or malformed sections fall back to their defaults
    so a hand-edited typo never stops the app from starting. */
    pub fn get<S: SettingsSection>(&self) -> S {
        let Some(value) = self.table.get(S::KEY) else {
            return S::default();
        };
        match value.clone().try_into() {
            Ok(section) => section,
            Err(error) => {
                tracing::warn!(section = S::KEY, %error, "settings section is invalid, using defaults");
                S::default()
            }
        }
    }

    /// Whether the stored `section` names `key`, as opposed to taking its default.
    pub fn section_has(&self, section: &str, key: &str) -> bool {
        self.table
            .get(section)
            .and_then(toml::Value::as_table)
            .is_some_and(|table| table.contains_key(key))
    }

    /// Replaces a section in memory. Call `save` to persist it.
    pub fn set<S: SettingsSection>(&mut self, section: &S) -> Result<(), SettingsError> {
        let value = toml::Value::try_from(section).map_err(|source| SettingsError::Encode {
            section: S::KEY,
            source,
        })?;
        if self.table.get(S::KEY) != Some(&value) {
            self.table.insert(S::KEY.to_owned(), value);
            self.dirty = true;
        }
        Ok(())
    }

    /// Reads a section, lets the caller change it, and stores the result.
    pub fn update<S: SettingsSection>(
        &mut self,
        change: impl FnOnce(&mut S),
    ) -> Result<(), SettingsError> {
        let mut section = self.get::<S>();
        change(&mut section);
        self.set(&section)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Writes the file atomically: a temporary file is written, then renamed over the old one.
    pub fn save(&mut self) -> Result<(), SettingsError> {
        if !self.dirty {
            return Ok(());
        }
        let io_error = |source| SettingsError::Io {
            path: self.path.clone(),
            source,
        };
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let text = toml::to_string_pretty(&self.table).map_err(|source| SettingsError::Encode {
            section: "settings",
            source,
        })?;
        let temporary = self.path.with_extension("toml.tmp");
        fs::write(&temporary, text).map_err(io_error)?;
        fs::rename(&temporary, &self.path).map_err(io_error)?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Sample {
        enabled: bool,
        name: String,
    }

    impl SettingsSection for Sample {
        const KEY: &'static str = "sample";
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dendri-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("settings.toml")
    }

    #[test]
    fn a_broken_file_is_set_aside_and_defaults_load() {
        let path = temp_file("broken");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[sample\nenabled = tru").unwrap();
        assert!(SettingsStore::load(&path).is_err());
        let (store, kept) = SettingsStore::load_or_recover(&path).unwrap();
        assert_eq!(store.get::<Sample>(), Sample::default());
        let kept = kept.expect("the broken file is kept");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "[sample\nenabled = tru");
        assert!(!path.exists());
        let (_, again) = SettingsStore::load_or_recover(&path).unwrap();
        assert!(again.is_none(), "a missing file is not broken");
    }

    #[test]
    fn missing_file_gives_defaults() {
        let store = SettingsStore::load(&temp_file("missing")).unwrap();
        assert_eq!(store.get::<Sample>(), Sample::default());
        assert!(!store.is_dirty());
    }

    #[test]
    fn round_trip_through_disk() {
        let path = temp_file("roundtrip");
        let mut store = SettingsStore::load(&path).unwrap();
        store
            .update::<Sample>(|sample| {
                sample.enabled = true;
                sample.name = "sprig".into();
            })
            .unwrap();
        assert!(store.is_dirty());
        store.save().unwrap();
        assert!(!store.is_dirty());

        let reloaded = SettingsStore::load(&path).unwrap();
        assert_eq!(
            reloaded.get::<Sample>(),
            Sample {
                enabled: true,
                name: "sprig".into()
            }
        );
    }

    #[test]
    fn malformed_section_falls_back_to_defaults() {
        let path = temp_file("malformed");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[sample]\nenabled = \"not a bool\"\n").unwrap();
        let store = SettingsStore::load(&path).unwrap();
        assert_eq!(store.get::<Sample>(), Sample::default());
    }

    #[test]
    fn invalid_toml_is_an_error() {
        let path = temp_file("invalid");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[sample\n").unwrap();
        assert!(matches!(
            SettingsStore::load(&path),
            Err(SettingsError::Parse { .. })
        ));
    }

    #[test]
    fn section_has_sees_only_stored_keys() {
        let path = temp_file("has");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[sample]\nenabled = true\n").unwrap();
        let store = SettingsStore::load(&path).unwrap();
        assert!(store.section_has("sample", "enabled"));
        assert!(!store.section_has("sample", "name"));
        assert!(!store.section_has("missing", "enabled"));
    }

    #[test]
    fn unchanged_section_is_not_dirty() {
        let mut store = SettingsStore::load(&temp_file("unchanged")).unwrap();
        store.set(&Sample::default()).unwrap();
        store.save().unwrap();
        store.set(&Sample::default()).unwrap();
        assert!(!store.is_dirty());
    }
}
