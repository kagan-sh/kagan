use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use url::Url;

use super::{
    HttpError, MAX_HEAD, Request, Response, io_error, is_forbidden_control, parse_content_length,
    parse_head, remaining,
};

const CURL_MAX_FILESIZE_EXIT: i32 = 63;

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
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    https_get_with(curl_program(), url, headers, request, deadline)
}

pub(super) fn https_get_with(
    program: &str,
    url: &Url,
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    let config = curl_config(url, headers)?;
    let head_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let connect_timeout = curl_seconds(request.connect_timeout.min(remaining(deadline)?));
    let max_time = curl_seconds(remaining(deadline)?);
    let max_filesize = request.limit.saturating_add(1);
    let mut command = curl_command(program);
    command
        .arg("--disable")
        .args([
            "--globoff",
            "--silent",
            "--show-error",
            "--max-redirs",
            "0",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
        ])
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
        .arg(body_file.path())
        .arg("--config")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(HttpError::Io)?;
    let write_result = if let Some(mut stdin) = child.stdin.take() {
        let result = stdin.write_all(config.as_bytes());
        drop(stdin);
        result
    } else {
        Ok(())
    };
    let output = child.wait_with_output().map_err(HttpError::Io)?;
    match output.status.code() {
        Some(0) => {}
        Some(CURL_MAX_FILESIZE_EXIT) => return Err(HttpError::TooBig),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let reason = if stderr.is_empty() {
                format!("curl exited with {}", output.status)
            } else {
                stderr
            };
            return Err(HttpError::Curl(reason));
        }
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
    let file = std::fs::File::open(body_file.path()).map_err(HttpError::Io)?;
    let mut limited = file.take(max_filesize);
    let mut body = Vec::new();
    limited.read_to_end(&mut body).map_err(io_error)?;
    Ok(Response {
        status,
        headers: response_headers,
        content_length,
        body,
    })
}
