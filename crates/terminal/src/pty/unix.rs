#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::cell::Cell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child as ProcessChild, Command};

use super::command::{CommandBuilder, PtySize};

pub(crate) struct PtyPair {
    pub(crate) master: MasterPty,
    pub(crate) slave: SlavePty,
}

pub(crate) struct MasterPty {
    fd: OwnedFd,
    writer_taken: Cell<bool>,
}

pub(crate) struct SlavePty {
    fd: OwnedFd,
}

pub(crate) struct Child(ProcessChild);

impl CommandBuilder {
    fn into_command(self) -> Command {
        let mut command = Command::new(self.program);
        command.args(self.args);
        if let Some(cwd) = self.cwd {
            command.current_dir(cwd);
        }
        for key in self.env_remove {
            command.env_remove(key);
        }
        for (key, value) in self.env {
            command.env(key, value);
        }
        command
    }
}

pub(crate) fn openpty(size: PtySize) -> io::Result<PtyPair> {
    let mut master = -1;
    let mut slave = -1;
    let mut winsize = libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty writes one new fd through each out pointer, and winsize is valid storage.
    if unsafe {
        libc::openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut winsize,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded and returned two new fds owned here.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    // SAFETY: openpty succeeded and returned two new fds owned here.
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    set_cloexec(master.as_raw_fd())?;
    set_cloexec(slave.as_raw_fd())?;
    Ok(PtyPair {
        master: MasterPty {
            fd: master,
            writer_taken: Cell::new(false),
        },
        slave: SlavePty { fd: slave },
    })
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: fcntl only reads flags on an open fd; a bad fd fails with EBADF.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above; F_SETFD changes only the close-on-exec flag on the live fd.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl MasterPty {
    pub(crate) fn try_clone_reader(&self) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(File::from(self.fd.try_clone()?)))
    }

    pub(crate) fn take_writer(&self) -> io::Result<Box<dyn Write + Send>> {
        if self.writer_taken.replace(true) {
            return Err(io::Error::other("writer already taken"));
        }
        Ok(Box::new(File::from(self.fd.try_clone()?)))
    }

    pub(crate) fn resize(&self, size: PtySize) -> io::Result<()> {
        let winsize = libc::winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: fd is an open pty master and winsize is valid storage for the ioctl.
        if unsafe {
            libc::ioctl(
                self.fd.as_raw_fd(),
                libc::TIOCSWINSZ as _,
                &raw const winsize,
            )
        } == -1
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

impl PtyPair {
    #[cfg_attr(
        target_os = "macos",
        expect(
            clippy::cast_lossless,
            reason = "TIOCSCTTY is c_uint on macOS while ioctl takes c_ulong"
        )
    )]
    pub(crate) fn spawn_command(&self, builder: CommandBuilder) -> io::Result<Child> {
        let mut command = builder.into_command();
        let slave_fd = self.slave.fd.as_raw_fd();
        // SAFETY: pre_exec runs between fork and exec; only async-signal-safe libc runs on owned fds.
        unsafe {
            command.pre_exec(move || {
                for signo in [
                    libc::SIGCHLD,
                    libc::SIGHUP,
                    libc::SIGINT,
                    libc::SIGQUIT,
                    libc::SIGTERM,
                    libc::SIGALRM,
                ] {
                    libc::signal(signo, libc::SIG_DFL);
                }
                let mut empty = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
                if libc::sigemptyset(empty.as_mut_ptr()) == -1 {
                    return Err(io::Error::last_os_error());
                }
                let empty = empty.assume_init();
                if libc::sigprocmask(libc::SIG_SETMASK, &raw const empty, std::ptr::null_mut())
                    == -1
                {
                    return Err(io::Error::last_os_error());
                }
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                for target in 0..=2 {
                    if libc::dup2(slave_fd, target) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                }
                if slave_fd > 2 {
                    libc::close(slave_fd);
                } else if libc::fcntl(slave_fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(Child(command.spawn()?))
    }
}

impl Child {
    pub(crate) fn process_id(&self) -> u32 {
        self.0.id()
    }

    pub(crate) fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }

    pub(crate) fn wait(&mut self) -> io::Result<()> {
        self.0.wait().map(|_| ())
    }
}
