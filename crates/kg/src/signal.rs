use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

static WRITE_FD: AtomicI32 = AtomicI32::new(-1);
static WRITE_OWNER: Mutex<Option<OwnedFd>> = Mutex::new(None);

#[cfg(not(target_os = "macos"))]
use libc::__errno_location as errno_location;
#[cfg(target_os = "macos")]
use libc::__error as errno_location;

extern "C" fn handle(_signal: libc::c_int) {
    // SAFETY: errno_location is async-signal-safe and points to this thread's errno; `fd` is a valid non-blocking pipe write end and `libc::write` is async-signal-safe.
    unsafe {
        let location = errno_location();
        let saved = *location;
        let fd = WRITE_FD.load(Ordering::Relaxed);
        if fd >= 0 {
            let byte = 1u8;
            libc::write(fd, (&raw const byte).cast(), 1);
        }
        *location = saved;
    }
}

fn open_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [-1; 2];
    // SAFETY: `fds` is writable, `pipe` returns two owned fds, and `FD_CLOEXEC`/`O_NONBLOCK` are valid on them.
    let (read_fd, write_fd) = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let read_fd = OwnedFd::from_raw_fd(fds[0]);
        let write_fd = OwnedFd::from_raw_fd(fds[1]);
        for fd in [read_fd.as_raw_fd(), write_fd.as_raw_fd()] {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let flags = libc::fcntl(write_fd.as_raw_fd(), libc::F_GETFL);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::fcntl(
            write_fd.as_raw_fd(),
            libc::F_SETFL,
            flags | libc::O_NONBLOCK,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        (read_fd, write_fd)
    };
    Ok((read_fd, write_fd))
}

pub(crate) fn install(on_signal: impl Fn() + Send + 'static) -> io::Result<()> {
    let (read_fd, write_fd) = open_pipe()?;
    let mut guard = WRITE_OWNER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    WRITE_FD.store(write_fd.as_raw_fd(), Ordering::SeqCst);
    *guard = Some(write_fd);
    drop(guard);

    // SAFETY: zeroed `sigaction` is valid; `handle` matches `sighandler_t` and `SA_RESTART` avoids spurious EINTR.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&raw mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGINT] {
            if libc::sigaction(signal, &raw const action, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }

    std::thread::Builder::new()
        .name("kg-signal".into())
        .spawn(move || {
            let mut buf = [0u8; 64];
            loop {
                // SAFETY: `read_fd` stays open for the lifetime of this loop and `buf` is valid writable memory.
                let n =
                    unsafe { libc::read(read_fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
                if n > 0 {
                    on_signal();
                } else if n == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
                {
                    break;
                }
            }
        })?;
    Ok(())
}
