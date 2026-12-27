use std::io;
use std::path::{Path, PathBuf};

use directories::{BaseDirs, ProjectDirs, UserDirs};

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
        let in_package = package_family_name().and_then(|family| {
            let base = BaseDirs::new()?;
            Self::in_package(&dirs, &base, &family)
        });
        Ok(in_package.unwrap_or_else(|| Self::at(dirs.config_dir(), dirs.data_local_dir())))
    }

    /** The folders for a copy installed as an MSIX package, such as the
    Microsoft Store's. Inside a package Windows writes new files under AppData
    to the package's own LocalCache folder, and shows them at the usual place
    only to programs in the package. The CLIs Dendri starts run outside it, so
    they would not find `bridge.json` or the files handed to them. The real
    LocalCache folders read the same from every program, in the package or not,
    and they are where 0.1.0's Store copy already kept its files. */
    fn in_package(dirs: &ProjectDirs, base: &BaseDirs, family: &str) -> Option<Self> {
        let cache = base
            .data_local_dir()
            .join("Packages")
            .join(family)
            .join("LocalCache");
        let config = dirs.config_dir().strip_prefix(base.config_dir()).ok()?;
        let data = dirs
            .data_local_dir()
            .strip_prefix(base.data_local_dir())
            .ok()?;
        Some(Self::at(
            &cache.join("Roaming").join(config),
            &cache.join("Local").join(data),
        ))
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

    /// Optional overrides for the dark look alone.
    pub fn dark_theme_file(&self) -> PathBuf {
        self.config_dir.join("theme-dark.toml")
    }

    /// Where the running app publishes the address the MCP bridge connects to.
    pub fn bridge_file(&self) -> PathBuf {
        self.data_dir.join("bridge.json")
    }

    /// The notes, the conversation and the history, in one database. Stays on this computer.
    pub fn archive_file(&self) -> PathBuf {
        self.data_dir.join("dendri.db")
    }

    /// Where 0.1.1 and earlier kept what Dendri learned about the user.
    pub fn earlier_memory_file(&self) -> PathBuf {
        self.data_dir.join("memory.json")
    }

    /// Where 0.1.1 and earlier kept the running conversation.
    pub fn earlier_conversation_file(&self) -> PathBuf {
        self.data_dir.join("conversation.json")
    }

    /// Where files from earlier versions wait for a while after they were taken over.
    pub fn backup_dir(&self) -> PathBuf {
        self.data_dir.join("backup")
    }

    /// The model lists each provider last reported, shown while they are asked again.
    pub fn models_cache_file(&self) -> PathBuf {
        self.data_dir.join("models.json")
    }

    /// The user's reminders. Stays on this computer.
    pub fn reminders_file(&self) -> PathBuf {
        self.data_dir.join("reminders.json")
    }

    /// Scratch folder for files handed to provider CLIs, such as MCP configs.
    pub fn runtime_dir(&self) -> PathBuf {
        self.data_dir.join("runtime")
    }

    /** The MCP config naming Dendri's tools that CLIs are handed. Dendri writes
    it at start, and the Store check reads it to start the bridge as a CLI would. */
    pub fn mcp_config_file(&self) -> PathBuf {
        self.runtime_dir().join("claude-mcp.json")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    /** Where a copy of `dendri-bridge` is kept for CLIs when Dendri runs from a
    package, one folder per version so a bridge still running never blocks the
    copy for the next. */
    pub fn bridge_copy_dir(&self) -> PathBuf {
        self.data_dir.join("bin")
    }
}

/// Whether this program runs as part of an MSIX package, such as the Store copy.
pub fn in_package() -> bool {
    package_family_name().is_some()
}

/// The package family name of this program, when it runs from an MSIX package.
#[cfg(windows)]
fn package_family_name() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

    let mut length = 0_u32;
    // SAFETY: asks only for the length; with no buffer only `length` is written.
    if unsafe { GetCurrentPackageFamilyName(&mut length, None) } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    let mut name = vec![0_u16; length as usize];
    // SAFETY: `name` holds `length` UTF-16 units, the size Windows asked for.
    let result =
        unsafe { GetCurrentPackageFamilyName(&mut length, Some(PWSTR(name.as_mut_ptr()))) };
    if result != ERROR_SUCCESS {
        return None;
    }
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]))
}

#[cfg(not(windows))]
fn package_family_name() -> Option<String> {
    None
}
/// The user's home folder, when the system reports one.
pub fn home_dir() -> Option<PathBuf> {
    UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}
