use std::io::{self, Write as _};

pub(crate) fn prompt_password(prompt: impl AsRef<str>) -> io::Result<String> {
    write!(io::stderr(), "{}", prompt.as_ref())?;
    io::stderr().flush()?;
    let _echo = EchoOff::new()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    writeln!(io::stderr())?;
    let line = line.strip_suffix('\n').unwrap_or(&line);
    Ok(line.strip_suffix('\r').unwrap_or(line).to_owned())
}

#[cfg(unix)]
struct EchoOff {
    fd: libc::c_int,
    original: libc::termios,
}

#[cfg(unix)]
impl EchoOff {
    fn new() -> io::Result<Self> {
        let fd = libc::STDIN_FILENO;
        let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
        // SAFETY: original points to valid storage that tcgetattr fills, then tcsetattr hides echo on stdin.
        unsafe {
            if libc::tcgetattr(fd, original.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let original = original.assume_init();
            let mut hidden = original;
            hidden.c_lflag &= !libc::ECHO;
            if libc::tcsetattr(fd, libc::TCSANOW, &raw const hidden) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { fd, original })
        }
    }
}

#[cfg(unix)]
impl Drop for EchoOff {
    fn drop(&mut self) {
        // SAFETY: fd is stdin and original holds the termios read before hiding echo.
        let _ = unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &raw const self.original) };
    }
}

#[cfg(windows)]
struct EchoOff {
    handle: windows_sys::Win32::Foundation::HANDLE,
    original: windows_sys::Win32::System::Console::CONSOLE_MODE,
}

#[cfg(windows)]
impl EchoOff {
    fn new() -> io::Result<Self> {
        use windows_sys::Win32::System::Console::{
            ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE, SetConsoleMode,
        };
        // SAFETY: GetStdHandle reads the process's standard input handle.
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut mode: windows_sys::Win32::System::Console::CONSOLE_MODE = 0;
        // SAFETY: handle is the standard input handle and mode is valid storage.
        if unsafe { GetConsoleMode(handle, &raw mut mode) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: handle is a console input handle and the mode was just read.
        if unsafe { SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            handle,
            original: mode,
        })
    }
}

#[cfg(windows)]
impl Drop for EchoOff {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Console::SetConsoleMode;
        // SAFETY: handle is the console input handle and original is its previous mode.
        let _ = unsafe { SetConsoleMode(self.handle, self.original) };
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs::File;
    use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
    use std::os::fd::{AsRawFd as _, FromRawFd as _};

    use super::prompt_password;

    #[test]
    fn the_secret_prompt_never_writes_to_stdout() {
        let mut stdout = tempfile::tempfile().unwrap();
        let mut stderr = tempfile::tempfile().unwrap();
        // SAFETY: the test owns its process, redirects and restores stdio, and closes every libc fd it opens.
        let result = unsafe {
            let mut master = -1;
            let mut slave = -1;
            assert_eq!(
                libc::openpty(
                    &raw mut master,
                    &raw mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ),
                0,
                "openpty failed"
            );
            let mut master = File::from_raw_fd(master);
            let slave = File::from_raw_fd(slave);
            master.write_all(b"hunter2\n").unwrap();
            let saved = [libc::dup(0), libc::dup(1), libc::dup(2)];
            assert!(saved.iter().all(|fd| *fd >= 0));
            libc::dup2(slave.as_raw_fd(), 0);
            libc::dup2(stdout.as_raw_fd(), 1);
            libc::dup2(stderr.as_raw_fd(), 2);
            let result = prompt_password("Secret: ");
            for (target, saved) in saved.iter().enumerate() {
                libc::dup2(*saved, i32::try_from(target).unwrap());
                libc::close(*saved);
            }
            result
        };
        assert_eq!(result.unwrap(), "hunter2");
        stdout.seek(SeekFrom::Start(0)).unwrap();
        let mut stdout_text = String::new();
        stdout.read_to_string(&mut stdout_text).unwrap();
        assert_eq!(stdout_text, "", "the prompt leaked into stdout");
        stderr.seek(SeekFrom::Start(0)).unwrap();
        let mut stderr_text = String::new();
        stderr.read_to_string(&mut stderr_text).unwrap();
        assert_eq!(stderr_text, "Secret: \n");
    }
}
