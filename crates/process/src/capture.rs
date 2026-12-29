use std::ffi::OsStr;
use std::io;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::time::Duration;

const MAX_CAPTURE_BYTES: usize = 8 * 1024 * 1024;

/// Output of a command that ran to completion.
#[derive(Debug)]
pub struct Captured {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// Runs `command` in an owned process tree, killing it after `limit` or when `stop` returns true.
///
/// # Errors
/// When the program cannot start, output cannot be read, it runs past `limit` (`TimedOut`), or
/// `stop` returns true first (`Interrupted`).
pub fn capture(command: Command, limit: Duration, stop: impl Fn() -> bool) -> io::Result<Captured> {
    run(command, Stdio::null(), limit, stop)
}

/// Runs `program` with `args` in an owned process tree, killing it after `limit` or when `stop`
/// returns true.
///
/// # Errors
/// As [`capture`].
pub fn capture_args(
    program: &OsStr,
    args: &[&str],
    limit: Duration,
    stop: impl Fn() -> bool,
) -> io::Result<Captured> {
    let mut command = Command::new(program);
    command.args(args);
    capture(command, limit, stop)
}

/// Like `capture`, with `input` as the program's standard input. The input is written to a file
/// first, so the program reads all of it and then sees the end of its input.
///
/// # Errors
/// As `capture`, and when the input cannot be written.
pub fn capture_with_input(
    command: Command,
    input: &[u8],
    limit: Duration,
    stop: impl Fn() -> bool,
) -> io::Result<Captured> {
    use io::{Seek as _, Write as _};

    let mut file = tempfile::tempfile()?;
    file.write_all(input)?;
    file.rewind()?;
    run(command, file.into(), limit, stop)
}

fn run(
    command: Command,
    stdin: Stdio,
    limit: Duration,
    stop: impl Fn() -> bool,
) -> io::Result<Captured> {
    use io::Seek as _;

    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut process = crate::Process::spawn(
        command,
        stdin,
        stdout.try_clone()?.into(),
        stderr.try_clone()?.into(),
    )?;
    let status = process
        .wait_within(limit, &stop)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "the program ran too long"))?;
    process.kill();
    stdout.rewind()?;
    stderr.rewind()?;
    let out = read_capped(stdout, MAX_CAPTURE_BYTES)?;
    let bytes = read_capped(stderr, MAX_CAPTURE_BYTES)?;
    Ok(Captured {
        code: status.code().unwrap_or(1),
        stdout: out,
        stderr: String::from_utf8_lossy(&bytes).trim().to_owned(),
    })
}

fn read_capped(reader: impl io::Read, cap: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(u64::try_from(cap).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the program wrote more than {cap} bytes"),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::{capture, read_capped};

    #[test]
    fn capture_refuses_output_over_its_cap() {
        let bytes = vec![b'x'; 17];
        let error = read_capped(bytes.as_slice(), 16).expect_err("over cap");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(read_capped(bytes.as_slice(), 17).unwrap(), bytes);
    }

    #[cfg(unix)]
    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[cfg(windows)]
    fn shell(script: &str) -> Command {
        let mut command = Command::new("cmd");
        command.args(["/C", script]);
        command
    }

    #[cfg(unix)]
    fn slow() -> Command {
        shell("sleep 10")
    }

    #[cfg(windows)]
    fn slow() -> Command {
        shell("ping -n 10 127.0.0.1 >NUL")
    }

    #[test]
    fn capture_keeps_stdout_stderr_and_the_code() {
        #[cfg(unix)]
        let command = shell("printf out; printf err >&2; exit 3");
        #[cfg(windows)]
        let command = shell("echo out & echo err 1>&2 & exit /b 3");
        let output = capture(command, Duration::from_secs(5), || false).unwrap();
        assert_eq!(output.code, 3);
        #[cfg(unix)]
        {
            assert_eq!(output.stdout, b"out");
            assert_eq!(output.stderr, "err");
        }
        #[cfg(windows)]
        {
            assert!(String::from_utf8_lossy(&output.stdout).contains("out"));
            assert!(output.stderr.contains("err"));
        }
    }

    #[test]
    fn capture_reports_a_stop_as_interrupted() {
        let error = capture(slow(), Duration::from_secs(5), || true).expect_err("stopped");
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    }
}
