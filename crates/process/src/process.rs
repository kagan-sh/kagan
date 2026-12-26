use std::io;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use async_process::Child;

/// Owns a child and kills its entire tree on drop, including after the child exits.
pub struct Process {
    child: Child,
    killed: bool,
    #[cfg(unix)]
    reaped: bool,
    #[cfg(windows)]
    job: Option<crate::Job>,
}

impl Process {
    /// Starts `command` in its own process group or Windows Job Object.
    /// `stdin`, `stdout`, and `stderr` are the child's stdio. On Windows the child is created
    /// suspended and resumed only after it is in the job, so a grandchild cannot start outside it.
    /// # Errors
    /// If the child cannot start or its tree cannot be owned.
    pub fn spawn(
        mut command: std::process::Command,
        stdin: std::process::Stdio,
        stdout: std::process::Stdio,
        stderr: std::process::Stdio,
    ) -> io::Result<Self> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            windows_sys::Win32::System::Threading::CREATE_NO_WINDOW
                | windows_sys::Win32::System::Threading::CREATE_SUSPENDED,
        );
        let child = async_process::Command::from(command)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()?;
        let process = Self {
            child,
            killed: false,
            #[cfg(unix)]
            reaped: false,
            #[cfg(windows)]
            job: None,
        };
        #[cfg(windows)]
        let mut process = process;
        #[cfg(windows)]
        {
            process.job = Some(crate::Job::assign(process.child.id())?);
            crate::job::resume(process.child.id())?;
        }
        Ok(process)
    }

    /// The owned child's pipes and exit status.
    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Kills every process in the tree.
    pub fn kill(&mut self) {
        if std::mem::replace(&mut self.killed, true) {
            return;
        }
        #[cfg(unix)]
        let signal = !self.reaped
            && rustix::process::Pid::from_raw(self.child.id().cast_signed())
                .is_some_and(leader_unreaped);
        // The tree may already have exited; nothing is left to report to.
        #[cfg(unix)]
        if signal && let Some(pid) = rustix::process::Pid::from_raw(self.child.id().cast_signed()) {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        #[cfg(unix)]
        if !signal {
            return;
        }
        #[cfg(windows)]
        if let Some(job) = self.job.take() {
            job.terminate();
        }
        let _ = self.child.kill();
    }

    /// Whether the child has exited, without reaping it.
    /// # Errors
    /// When the wait fails before the process exits.
    #[cfg(unix)]
    pub fn has_exited(&self) -> io::Result<bool> {
        let Some(pid) = rustix::process::Pid::from_raw(self.child.id().cast_signed()) else {
            return Ok(false);
        };
        Ok(wait_id(
            pid,
            rustix::process::WaitIdOptions::EXITED
                | rustix::process::WaitIdOptions::NOWAIT
                | rustix::process::WaitIdOptions::NOHANG,
        )?
        .is_some())
    }

    #[cfg(unix)]
    pub fn mark_reaped(&mut self) {
        self.reaped = true;
    }

    /// Waits up to `limit` for the child to exit, then kills the tree and returns `None`.
    /// When `stop` returns true first, it kills the tree and fails.
    /// # Errors
    /// When the child's status cannot be read, or `stop` returns true (`Interrupted`).
    pub fn wait_within(
        &mut self,
        limit: Duration,
        stop: impl Fn() -> bool,
    ) -> io::Result<Option<ExitStatus>> {
        let started = Instant::now();
        loop {
            if let Some(status) = self.poll_exit()? {
                return Ok(Some(status));
            }
            if stop() {
                self.kill();
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "the program was stopped",
                ));
            }
            if started.elapsed() > limit {
                self.kill();
                return Ok(None);
            }
            std::thread::sleep(
                (started.elapsed() / 4).clamp(Duration::from_millis(1), Duration::from_millis(20)),
            );
        }
    }

    #[cfg(unix)]
    fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        let pid = rustix::process::Pid::from_raw(self.child.id().cast_signed());
        if let Some(pid) = pid
            && wait_id(
                pid,
                rustix::process::WaitIdOptions::EXITED
                    | rustix::process::WaitIdOptions::NOWAIT
                    | rustix::process::WaitIdOptions::NOHANG,
            )?
            .is_some()
        {
            self.kill();
            let status = self.child.try_status()?;
            self.reaped = true;
            return Ok(status);
        }
        Ok(None)
    }

    #[cfg(not(unix))]
    fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_status()
    }
}

#[cfg(unix)]
fn wait_id(
    pid: rustix::process::Pid,
    options: rustix::process::WaitIdOptions,
) -> io::Result<Option<rustix::process::WaitIdStatus>> {
    loop {
        match rustix::process::waitid(rustix::process::WaitId::Pid(pid), options) {
            Ok(status) => return Ok(status),
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(unix)]
fn leader_unreaped(pid: rustix::process::Pid) -> bool {
    wait_id(
        pid,
        rustix::process::WaitIdOptions::EXITED
            | rustix::process::WaitIdOptions::NOWAIT
            | rustix::process::WaitIdOptions::NOHANG,
    )
    .is_ok()
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
    }
}

impl std::fmt::Debug for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Process")
            .field("pid", &self.child.id())
            .field("killed", &self.killed)
            .finish_non_exhaustive()
    }
}
