/*!
    Starting Dendri when the user signs in to Windows. The zip build adds itself
    to the user's own Run list in the registry, the same place Windows' Startup
    apps page reads, so the user can also turn it off there. The Microsoft Store
    build runs in a package, whose registry writes Windows keeps to the package,
    so it uses the startup task its manifest declares instead, which the same
    Startup apps page lists.
*/

/// The name Dendri's entry has in the Run list.
const ENTRY: &str = "Dendri";

/// The startup task's id in the package manifest, `packaging/msix/AppxManifest.xml`.
const TASK_ID: &str = "DendriStartup";

/// Whether this copy of Dendri can start itself at sign-in.
pub fn available() -> bool {
    cfg!(windows)
}

/// Whether Dendri starts when the user signs in.
pub fn enabled() -> bool {
    if dendri_core::in_package() {
        task::enabled(TASK_ID)
    } else {
        imp::enabled(ENTRY)
    }
}

/// Starts this copy of Dendri at sign-in, or stops doing so.
pub fn set_enabled(on: bool) -> Result<(), String> {
    if !available() {
        return Err("This copy of Dendri cannot start itself when you sign in.".into());
    }
    if dendri_core::in_package() {
        return task::set_enabled(TASK_ID, on);
    }
    if on {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        // Quoted, so a folder with spaces in its name still runs the right program.
        imp::add(ENTRY, &format!("\"{}\"", program.display()))
    } else {
        imp::remove(ENTRY)
    }
}

#[cfg(windows)]
mod imp {
    use crate::registry::{self, Hive};

    /// The user's own list of programs Windows starts at sign-in.
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    pub fn enabled(entry: &str) -> bool {
        registry::read(Hive::User, RUN_KEY, entry).is_some()
    }

    pub fn add(entry: &str, command: &str) -> Result<(), String> {
        registry::write(RUN_KEY, entry, command).map_err(|error| {
            format!("Could not add Dendri to the programs that start at sign-in: {error}")
        })
    }

    pub fn remove(entry: &str) -> Result<(), String> {
        registry::remove(RUN_KEY, entry).map_err(|error| {
            format!("Could not remove Dendri from the programs that start at sign-in: {error}")
        })
    }
}

/// The package's startup task, for the Store copy.
#[cfg(windows)]
mod task {
    use windows::core::HSTRING;
    use windows::ApplicationModel::{StartupTask, StartupTaskState};

    fn find(id: &str) -> windows::core::Result<StartupTask> {
        StartupTask::GetAsync(&HSTRING::from(id))?.get()
    }

    pub fn enabled(id: &str) -> bool {
        find(id).and_then(|task| task.State()).is_ok_and(|state| {
            state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
        })
    }

    pub fn set_enabled(id: &str, on: bool) -> Result<(), String> {
        let task = find(id).map_err(|error| {
            format!("Could not find Dendri's startup task: {}", error.message())
        })?;
        if !on {
            return task.Disable().map_err(|error| {
                format!(
                    "Could not stop Dendri starting at sign-in: {}",
                    error.message()
                )
            });
        }
        let state = task
            .RequestEnableAsync()
            .and_then(|operation| operation.get())
            .map_err(|error| format!("Could not start Dendri at sign-in: {}", error.message()))?;
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => Ok(()),
            StartupTaskState::DisabledByUser => Err(
                "Windows has this turned off. Turn Dendri on in Windows Settings > Apps > Startup."
                    .into(),
            ),
            _ => Err("Your organization's policy keeps Dendri from starting at sign-in.".into()),
        }
    }
}

#[cfg(not(windows))]
mod task {
    pub fn enabled(_id: &str) -> bool {
        false
    }

    pub fn set_enabled(_id: &str, _on: bool) -> Result<(), String> {
        Err("Starting at sign-in works on Windows only.".into())
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn enabled(_entry: &str) -> bool {
        false
    }

    pub fn add(_entry: &str, _command: &str) -> Result<(), String> {
        Err("Starting at sign-in works on Windows only.".into())
    }

    pub fn remove(_entry: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::imp;

    /// Adds and removes a test entry, leaving Dendri's own entry alone.
    #[test]
    fn an_entry_can_be_added_and_removed() {
        if dendri_core::in_package() {
            return;
        }
        let entry = "DendriStartupTest";
        imp::add(entry, "\"C:\\Dendri Test\\dendri.exe\"").expect("the entry is added");
        assert!(imp::enabled(entry));
        imp::remove(entry).expect("the entry is removed");
        assert!(!imp::enabled(entry));
        imp::remove(entry).expect("removing it twice is fine");
    }
}
