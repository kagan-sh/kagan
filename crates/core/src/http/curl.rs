#[cfg(any(test, feature = "test"))]
use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::path::Path;
#[cfg(any(test, feature = "test"))]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use url::Url;

use super::{
    HttpError, MAX_HEAD, Request, Response, io_error, is_forbidden_control, parse_content_length,
    parse_head, remaining,
};

const CURL_MAX_FILESIZE_EXIT: i32 = 63;

#[cfg(any(test, feature = "test"))]
thread_local! {
    static TEST_PROGRAM: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

#[cfg(any(test, feature = "test"))]
pub(super) fn with_test_program<R>(program: &Path, body: impl FnOnce() -> R) -> R {
    struct Reset(Option<PathBuf>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PROGRAM.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = TEST_PROGRAM.with(|slot| slot.borrow_mut().replace(program.to_path_buf()));
    let _reset = Reset(previous);
    body()
}

fn active_program() -> String {
    #[cfg(any(test, feature = "test"))]
    if let Some(path) = TEST_PROGRAM.with(|slot| slot.borrow().clone()) {
        return path.to_string_lossy().into_owned();
    }
    curl_program().to_owned()
}

#[derive(Clone, Copy)]
enum HttpErrors {
    ReturnStatus,
    Fail,
}

#[cfg(target_os = "macos")]
fn curl_program() -> &'static str {
    "/usr/bin/curl"
}

#[cfg(target_os = "windows")]
fn curl_program() -> &'static str {
    r"C:\Windows\System32\curl.exe"
}

#[cfg(all(unix, not(target_os = "macos")))]
fn curl_program() -> &'static str {
    if std::path::Path::new("/usr/bin/curl").is_file() {
        "/usr/bin/curl"
    } else {
        "curl"
    }
}

#[cfg(not(target_os = "windows"))]
fn curl_command(program: &str) -> Command {
    Command::new(program)
}

#[cfg(target_os = "windows")]
fn curl_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt as _;
    let mut command = Command::new(program);
    command.creation_flags(0x0800_0000);
    command
}

fn curl_seconds(duration: Duration) -> String {
    let duration = duration.max(Duration::from_millis(1));
    if duration.subsec_nanos() == 0 {
        duration.as_secs().to_string()
    } else {
        format!("{:.3}", duration.as_secs_f64())
    }
}

pub(super) fn curl_config(url: &Url, headers: &[(String, String)]) -> Result<String, HttpError> {
    let mut config = String::new();
    config.push_str("url = ");
    config.push_str(&config_quote(url.as_str()).ok_or(HttpError::UnsupportedUrl)?);
    config.push('\n');
    for (name, value) in headers {
        let header = format!("{name}: {value}");
        config.push_str("header = ");
        config.push_str(&config_quote(&header).ok_or(HttpError::InvalidHeader)?);
        config.push('\n');
    }
    Ok(config)
}

pub(super) fn config_quote(value: &str) -> Option<String> {
    if value.bytes().any(is_forbidden_control) {
        return None;
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    Some(quoted)
}

pub(super) fn https_get(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    let program = active_program();
    https_get_with(&program, url, method, body, headers, request, deadline)
}

pub(super) fn https_get_with(
    program: &str,
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let (status, response_headers, content_length) = run_curl(
        program,
        url,
        method,
        body,
        headers,
        request,
        deadline,
        body_file.path(),
        request.cancel,
        HttpErrors::ReturnStatus,
        request.limit,
    )?;
    let mut file = std::fs::File::open(body_file.path()).map_err(HttpError::Io)?;
    let mut body = Vec::new();
    std::io::Read::by_ref(&mut file)
        .take(request.limit.saturating_add(2))
        .read_to_end(&mut body)
        .map_err(io_error)?;
    if body.len() as u64 > request.limit {
        return Err(HttpError::TooBig(request.limit));
    }
    Ok(Response {
        status,
        headers: response_headers,
        content_length,
        body,
        url: url.to_string(),
    })
}

pub(super) fn https_download_to(
    url: &Url,
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
    output: &Path,
    cancel: &AtomicBool,
    limit: u64,
) -> Result<CurlHead, HttpError> {
    let program = active_program();
    run_curl(
        &program,
        url,
        "GET",
        &[],
        headers,
        request,
        deadline,
        output,
        Some(cancel),
        HttpErrors::Fail,
        limit,
    )
}

type CurlHead = (u16, Vec<(String, String)>, Option<u64>);

#[expect(
    clippy::too_many_arguments,
    reason = "the curl transport takes the request and its output target"
)]
fn run_curl(
    program: &str,
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
    output: &Path,
    cancel: Option<&AtomicBool>,
    http_errors: HttpErrors,
    limit: u64,
) -> Result<CurlHead, HttpError> {
    let config = curl_config(url, headers)?;
    let head_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let upload = if body.is_empty() {
        None
    } else {
        let mut file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
        file.write_all(body).map_err(HttpError::Io)?;
        file.flush().map_err(HttpError::Io)?;
        Some(file)
    };
    let connect_timeout = curl_seconds(request.connect_timeout.min(remaining(deadline)?));
    let max_time = curl_seconds(remaining(deadline)?);
    let max_filesize = limit.saturating_add(1);
    let stall = request
        .stall_timeout
        .map(|duration| duration.as_secs().max(1).to_string());
    let mut command = curl_command(program);
    command
        .arg("--disable")
        .args([
            "--globoff",
            "--silent",
            "--show-error",
            "--noproxy",
            "*",
            "--max-redirs",
            "0",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
        ])
        .args(["--request", method])
        .args([
            "--connect-timeout",
            &connect_timeout,
            "--max-time",
            &max_time,
        ])
        .arg("--max-filesize")
        .arg(max_filesize.to_string())
        .arg("--dump-header")
        .arg(head_file.path())
        .arg("--output")
        .arg(output)
        .arg("--config")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(stall) = &stall {
        command.args(["--speed-limit", "1", "--speed-time", stall]);
    }
    if matches!(http_errors, HttpErrors::Fail) {
        command.arg("--fail");
    }
    if let Some(upload) = &upload {
        command
            .arg("--data-binary")
            .arg(format!("@{}", upload.path().display()));
    }
    let mut child = command.spawn().map_err(HttpError::Io)?;
    let write_result = if let Some(mut stdin) = child.stdin.take() {
        let result = stdin.write_all(config.as_bytes());
        drop(stdin);
        result
    } else {
        Ok(())
    };
    let status = wait_for_curl(&mut child, cancel)?;
    let failed_http = matches!(http_errors, HttpErrors::Fail) && status.code() == Some(22);
    if status.code() != Some(0) && !failed_http {
        return Err(if status.code() == Some(CURL_MAX_FILESIZE_EXIT) {
            HttpError::TooBig(limit)
        } else {
            curl_failure(&mut child, status)
        });
    }
    write_result.map_err(|error| HttpError::Curl(error.to_string()))?;
    let mut head = Vec::new();
    std::fs::File::open(head_file.path())
        .map_err(HttpError::Io)?
        .take(MAX_HEAD as u64 + 1)
        .read_to_end(&mut head)
        .map_err(io_error)?;
    if head.len() > MAX_HEAD {
        return Err(HttpError::Malformed("reply head is too large".to_owned()));
    }
    let (status, response_headers) = parse_head(&head)?;
    let content_length = parse_content_length(&response_headers)?;
    Ok((status, response_headers, content_length))
}

fn wait_for_curl(
    child: &mut std::process::Child,
    cancel: Option<&AtomicBool>,
) -> Result<std::process::ExitStatus, HttpError> {
    let Some(cancel) = cancel else {
        return child.wait().map_err(HttpError::Io);
    };
    loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HttpError::Cancelled);
        }
        match child.try_wait().map_err(HttpError::Io)? {
            Some(status) => return Ok(status),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn curl_failure(child: &mut std::process::Child, status: std::process::ExitStatus) -> HttpError {
    let stderr = child.stderr.take().map_or_else(String::new, |mut pipe| {
        let mut text = String::new();
        let _ = pipe.read_to_string(&mut text);
        text.trim().to_owned()
    });
    let reason = if stderr.is_empty() {
        format!("curl exited with {status}")
    } else {
        stderr
    };
    HttpError::Curl(reason)
}
