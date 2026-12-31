#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::{
    ffi::OsStr,
    io,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use kg_domain::OpError;

use super::{Client, location};
use crate::data_folder::non_empty;

const START_TIMEOUT: Duration = Duration::from_secs(10);

impl Client {
    pub(crate) fn connect_or_start(safe_mode: bool) -> io::Result<Self> {
        let location = location()?;
        match Self::open(&location) {
            Ok(client) => return Ok(client),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
            Err(_) => {}
        }
        if non_empty(std::env::var_os("KG_NO_START")).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "no kagan app is listening on {}; start it first",
                    location.to_string_lossy()
                ),
            ));
        }
        start_headless(&location, safe_mode)?;
        wait_for_socket(&location, START_TIMEOUT).map_err(|error| start_failed(&location, error))
    }

    pub(crate) fn connect_cli(safe_mode: bool, target: Option<&OsStr>) -> Result<Self, OpError> {
        match target {
            Some(target) => Self::connect_target(target),
            None => Self::connect_or_start(safe_mode).map_err(OpError::from),
        }
    }
}

pub(crate) fn wait_for_socket(location: &OsStr, timeout: Duration) -> io::Result<Client> {
    let deadline = Instant::now() + timeout;
    loop {
        match Client::open(location) {
            Ok(client) => return Ok(client),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error),
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

// The app we started may have died on the data folder lock, because another app holds it. Say so,
// rather than a plain timeout.
fn start_failed(location: &OsStr, error: io::Error) -> io::Error {
    let holder = crate::data_folder::data_dir_from_env()
        .and_then(|dir| crate::data_folder::folder_holder(&dir))
        .ok()
        .flatten();
    match holder {
        Some(holder) => io::Error::other(format!(
            "this data folder is in use by {holder}, and no app answers on {}",
            location.to_string_lossy()
        )),
        None => error,
    }
}

pub(crate) enum Start {
    Bundle(Command),
    Bare(Command),
}

impl Start {
    #[cfg(test)]
    pub(crate) fn command(&self) -> &Command {
        match self {
            Self::Bundle(command) | Self::Bare(command) => command,
        }
    }

    fn command_mut(&mut self) -> &mut Command {
        match self {
            Self::Bundle(command) | Self::Bare(command) => command,
        }
    }
}

pub(crate) fn headless(exe: &Path, safe_mode: bool) -> Start {
    let bundle = dunce::canonicalize(exe)
        .ok()
        .and_then(|exe| crate::update::bundle(&exe));
    let mut start = match bundle {
        Some(app) => {
            let mut open = Command::new("/usr/bin/open");
            open.args(["-g", "-n"]).arg(app).arg("--args");
            Start::Bundle(open)
        }
        None => Start::Bare(Command::new(exe)),
    };
    let command = start.command_mut();
    if safe_mode {
        command.arg("--safe-mode");
    }
    command.arg("--headless");
    start
}

pub(crate) fn start_command(exe: &Path, location: &OsStr, safe_mode: bool) -> io::Result<Start> {
    let mut start = headless(exe, safe_mode);
    match &mut start {
        Start::Bundle(command) => {
            command.env("KG_SOCKET", std::path::absolute(location)?);
            if let Some(data) = non_empty(std::env::var_os("KG_DATA_DIR")) {
                command.env("KG_DATA_DIR", std::path::absolute(data)?);
            }
        }
        Start::Bare(command) => {
            command.env("KG_SOCKET", location);
        }
    }
    let command = start.command_mut();
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
        crate::pipe::stop_inheriting_std_handles();
        std::os::windows::process::CommandExt::creation_flags(
            command,
            DETACHED_PROCESS | CREATE_NO_WINDOW,
        );
    }
    Ok(start)
}

pub(crate) fn wait_open(mut command: Command) -> io::Result<()> {
    command.stderr(Stdio::piped());
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    let message = if stderr.is_empty() {
        format!("open failed with {}", output.status)
    } else {
        stderr.to_owned()
    };
    Err(io::Error::other(message))
}

fn start_headless(location: &OsStr, safe_mode: bool) -> io::Result<()> {
    match start_command(&std::env::current_exe()?, location, safe_mode)? {
        Start::Bundle(command) => wait_open(command),
        Start::Bare(mut command) => command.spawn().map(drop),
    }
}

#[cfg(feature = "desktop")]
pub(crate) fn open_remote_window(alias: &str) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("connect")
        .arg(alias)
        .arg("--app")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
        crate::pipe::stop_inheriting_std_handles();
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            DETACHED_PROCESS | CREATE_NO_WINDOW,
        );
    }
    command.spawn().map(drop)
}
