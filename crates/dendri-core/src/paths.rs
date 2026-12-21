use std::io;
use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};

/// Identifiers used to resolve per-user folders on every platform.
const QUALIFIER: &str = "dev";
const ORGANIZATION: &str = "Cresmar";
const APPLICATION: &str = "Dendri";

/// Per-user folders Dendri reads and writes.
#[derive(Debug, Clone)]
pub struct AppPaths {
    config_dir: PathBuf,
    data_dir: PathBuf,
}

impl AppPaths {
    /// Resolves the platform folders, failing when the OS reports no home folder.
    pub fn resolve() -> io::Result<Self> {
        let dirs = ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "no home folder for this user")
        })?;
        Ok(Self::at(dirs.config_dir(), dirs.data_local_dir()))
    }

    /// Uses explicit folders, for tests and portable setups.
    pub fn at(config_dir: &Path, data_dir: &Path) -> Self {
        Self {
            config_dir: config_dir.to_path_buf(),
            data_dir: data_dir.to_path_buf(),
        }
    }

    /// Creates both folders if they are missing.
    pub fn ensure(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.data_dir)
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The settings file every feature stores its own section in.
    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    /// Optional user overrides for the design tokens.
    pub fn theme_file(&self) -> PathBuf {
        self.config_dir.join("theme.toml")
    }

    /// Where the running app publishes the address the MCP bridge connects to.
    pub fn bridge_file(&self) -> PathBuf {
        self.data_dir.join("bridge.json")
    }

    /// What Dendri has learned about the user. Stays on this computer.
    pub fn memory_file(&self) -> PathBuf {
        self.data_dir.join("memory.json")
    }

    /// The running conversation with Dendri. Stays on this computer until the user starts fresh.
    pub fn conversation_file(&self) -> PathBuf {
        self.data_dir.join("conversation.json")
    }

    /// Scratch folder for files handed to provider CLIs, such as MCP configs.
    pub fn runtime_dir(&self) -> PathBuf {
        self.data_dir.join("runtime")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
}
/// The user's home folder, when the system reports one.
pub fn home_dir() -> Option<PathBuf> {
    UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}
