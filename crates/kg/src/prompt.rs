use std::io::{self, Write as _};

pub(crate) fn prompt_password(prompt: impl AsRef<str>) -> io::Result<String> {
    write!(io::stdout(), "{}", prompt.as_ref())?;
    io::stdout().flush()?;
    let _echo = EchoOff::new()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    writeln!(io::stdout())?;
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
        // SAFETY: original points to valid storage; tcgetattr fills it on success.
        if unsafe { libc::tcgetattr(fd, original.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: tcgetattr succeeded and initialised original.
        let original = unsafe { original.assume_init() };
        let mut hidden = original;
        hidden.c_lflag &= !libc::ECHO;
        // SAFETY: fd is stdin and hidden is an initialised termios value.
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw const hidden) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd, original })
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
