#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use kg_domain::OpError;

use crate::host::database::Result;

pub(crate) const SCRIPT_LIMIT: Duration = Duration::from_mins(10);

pub(crate) fn shell_from(path: Option<&std::ffi::OsStr>, name: &str) -> Result<PathBuf> {
    kg_process::find_program(Path::new("sh"), path, kg_process::pathext().as_deref())
        .ok_or_else(|| OpError::Failed(format!("sh is not on PATH, so {name} did not run.")))
}

pub(crate) fn run_script(
    root: &Path,
    script: &Path,
    name: &str,
    limit: Duration,
    variables: &[(OsString, OsString)],
) -> Result<()> {
    let shell = shell_from(kg_process::user_path().as_deref(), name)?;
    let mut log = StderrFile::create()
        .map_err(|error| OpError::Failed(format!("{name} could not start: {error}")))?;
    let stderr = log
        .stdio()
        .map_err(|error| OpError::Failed(format!("{name} could not start: {error}")))?;
    let mut command = std::process::Command::new(shell);
    command
        .current_dir(root)
        .envs(variables.iter().map(|(name, value)| (name, value)))
        .arg(script);
    let mut process = kg_process::Process::spawn(command, Stdio::null(), Stdio::null(), stderr)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                OpError::Failed(format!("sh is not on PATH, so {name} did not run."))
            } else {
                OpError::Failed(format!("{name} could not start: {error}"))
            }
        })?;
    match wait_child(&mut process, limit) {
        Wait::TimedOut => Err(OpError::Failed(timeout_message(name, limit))),
        Wait::Failed(error) => Err(OpError::Failed(format!("{name} could not finish: {error}"))),
        Wait::Exited(status) if status.success() => Ok(()),
        Wait::Exited(status) => Err(script_error(name, status, &log.text())),
    }
}

enum Wait {
    Exited(std::process::ExitStatus),
    TimedOut,
    Failed(String),
}

fn wait_child(process: &mut kg_process::Process, limit: Duration) -> Wait {
    match process.wait_within(limit, || false) {
        Ok(Some(status)) => Wait::Exited(status),
        Ok(None) => {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if process
                    .child()
                    .try_status()
                    .is_ok_and(|status| status.is_some())
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Wait::TimedOut
        }
        Err(error) => Wait::Failed(error.to_string()),
    }
}

fn timeout_message(name: &str, limit: Duration) -> String {
    if limit.as_secs() == SCRIPT_LIMIT.as_secs() {
        format!("{name} ran longer than 10 minutes.")
    } else {
        format!("{name} timed out.")
    }
}

fn script_error(name: &str, status: std::process::ExitStatus, stderr: &str) -> OpError {
    let why = match status.code() {
        Some(code) => format!("{name} failed (exit {code})."),
        None => format!("{name} was stopped by a signal."),
    };
    let message = if stderr.is_empty() {
        why
    } else {
        format!("{why} {stderr}")
    };
    OpError::Failed(message)
}

struct StderrFile {
    file: std::fs::File,
}

impl StderrFile {
    fn create() -> std::io::Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
        })
    }

    fn stdio(&self) -> std::io::Result<Stdio> {
        Ok(Stdio::from(self.file.try_clone()?))
    }

    fn text(&mut self) -> String {
        use std::io::{Read as _, Seek as _};
        if self.file.rewind().is_err() {
            return String::new();
        }
        let mut bytes = [0_u8; 512];
        let read = self.file.read(&mut bytes).unwrap_or(0);
        let text = String::from_utf8_lossy(&bytes[..read]);
        let trimmed = text.trim();
        let mut out: String = trimmed.chars().take(200).collect();
        if trimmed.chars().nth(200).is_some() || read == bytes.len() {
            out.push('…');
        }
        out
    }
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
