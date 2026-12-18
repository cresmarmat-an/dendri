/*!
    Child processes that can be stopped together with everything they started.
    Killing only a shell leaves the programs it launched running and holding its
    output pipes open, so a timed-out command would never finish.
*/

use std::io;
use std::process::{Child, Command};

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::io::AsRawHandle as _;
    use std::process::Child;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };

    /// Exit code given to every process in a stopped tree.
    const STOPPED_CODE: u32 = 1;

    /** A job object holding the child and, by inheritance, what it starts. The
    job is only ended on purpose, so programs a finished command opened keep running. */
    pub struct Tree(HANDLE);

    // SAFETY: a job handle is a kernel handle usable from any thread.
    unsafe impl Send for Tree {}

    impl Tree {
        pub fn adopt(child: &Child) -> io::Result<Self> {
            // SAFETY: an unnamed job with default security.
            let job =
                unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
            let tree = Self(job);
            let process = HANDLE(child.as_raw_handle());
            // SAFETY: both handles are open; the child handle stays owned by `child`.
            unsafe { AssignProcessToJobObject(tree.0, process) }.map_err(io::Error::other)?;
            Ok(tree)
        }

        pub fn stop(&self, child: &mut Child) -> io::Result<()> {
            // SAFETY: `self.0` is the open job this tree created.
            unsafe { TerminateJobObject(self.0, STOPPED_CODE) }.map_err(io::Error::other)?;
            child.wait().map(drop)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            // SAFETY: closing the job handle this tree owns; its processes keep running.
            if let Err(error) = unsafe { CloseHandle(self.0) } {
                tracing::debug!("could not close a job handle: {error}");
            }
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::process::Child;

    /// The child leads its own process group, so the group can be stopped as one.
    pub struct Tree(libc::pid_t);

    impl Tree {
        pub fn adopt(child: &Child) -> io::Result<Self> {
            libc::pid_t::try_from(child.id())
                .map(Self)
                .map_err(io::Error::other)
        }

        pub fn stop(&self, child: &mut Child) -> io::Result<()> {
            // SAFETY: signals the process group this child leads; no memory is shared.
            if unsafe { libc::kill(-self.0, libc::SIGKILL) } != 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error);
                }
            }
            child.wait().map(drop)
        }
    }
}

/// A started process and everything it starts.
pub struct ProcessTree {
    child: Child,
    tree: imp::Tree,
}

impl ProcessTree {
    /// Starts `command` so the whole tree can be stopped later.
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        match imp::Tree::adopt(&child) {
            Ok(tree) => Ok(Self { child, tree }),
            Err(error) => {
                // Without a tree it could not be stopped later, so it does not get to run.
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Stops the process and everything it started, then reaps it.
    pub fn stop(&mut self) -> io::Result<()> {
        self.tree.stop(&mut self.child)
    }
}
