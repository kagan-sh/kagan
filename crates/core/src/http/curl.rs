#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
#[cfg(any(test, feature = "test"))]
use std::cell::RefCell;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
#[cfg(any(test, feature = "test"))]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use url::Url;

use super::message::{
    HttpError, MAX_HEAD, Proxy, Request, Response, io_error, is_forbidden_control,
    parse_content_length, parse_head, remaining,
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
    address: Option<SocketAddr>,
) -> Result<Response, HttpError> {
    let program = active_program();
    let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let (status, response_headers, content_length) = run_curl(&CurlJob {
        program: &program,
        url,
        method,
        body,
        headers,
        request,
        deadline,
        output: body_file.path(),
        http_errors: HttpErrors::ReturnStatus,
        limit: request.limit,
        address,
    })?;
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
    limit: u64,
    address: Option<SocketAddr>,
) -> Result<CurlHead, HttpError> {
    let program = active_program();
    run_curl(&CurlJob {
        program: &program,
        url,
        method: "GET",
        body: &[],
        headers,
        request,
        deadline,
        output,
        http_errors: HttpErrors::Fail,
        limit,
        address,
    })
}

type CurlHead = (u16, Vec<(String, String)>, Option<u64>);

#[derive(Clone, Copy)]
struct CurlJob<'a> {
    program: &'a str,
    url: &'a Url,
    method: &'a str,
    body: &'a [u8],
    headers: &'a [(String, String)],
    request: &'a Request<'a>,
    deadline: Instant,
    output: &'a Path,
    http_errors: HttpErrors,
    limit: u64,
    address: Option<SocketAddr>,
}

fn run_curl(job: &CurlJob<'_>) -> Result<CurlHead, HttpError> {
    let CurlJob {
        program,
        url,
        method,
        body,
        headers,
        request,
        deadline,
        output,
        http_errors,
        limit,
        address,
    } = *job;
    let cancel = request.cancel;
    let config = curl_config(url, headers)?;
    let head_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    let upload = upload_body(body)?;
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
    if matches!(request.proxy, Proxy::Refuse) {
        command.args(["--noproxy", "*"]);
    }
    if let Some(address) = address {
        command.args(["--resolve", &resolve_arg(url, address)?]);
    }
    if let Some(upload) = &upload {
        command
            .arg("--data-binary")
            .arg(format!("@{}", upload.path().display()));
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            HttpError::MissingCurl
        } else {
            HttpError::Io(error)
        }
    })?;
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
            curl_failure(&mut child, status, url)
        });
    }
    write_result.map_err(|error| HttpError::Curl(error.to_string()))?;
    read_head(head_file.path())
}

fn read_head(path: &Path) -> Result<CurlHead, HttpError> {
    let mut head = Vec::new();
    std::fs::File::open(path)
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

fn upload_body(body: &[u8]) -> Result<Option<tempfile::NamedTempFile>, HttpError> {
    if body.is_empty() {
        return Ok(None);
    }
    let mut file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
    file.write_all(body).map_err(HttpError::Io)?;
    file.flush().map_err(HttpError::Io)?;
    Ok(Some(file))
}

fn resolve_arg(url: &Url, address: SocketAddr) -> Result<String, HttpError> {
    let host = url.host_str().ok_or(HttpError::UnsupportedUrl)?;
    let port = url
        .port_or_known_default()
        .ok_or(HttpError::UnsupportedUrl)?;
    let ip = match address.ip() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    Ok(format!("{host}:{port}:{ip}"))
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

fn curl_failure(
    child: &mut std::process::Child,
    status: std::process::ExitStatus,
    url: &Url,
) -> HttpError {
    let host = url.host_str().unwrap_or("the server");
    match status.code() {
        Some(6) => return HttpError::Curl(format!("could not find {host}")),
        Some(7) => return HttpError::Curl(format!("could not connect to {host}")),
        Some(28) => return HttpError::Timeout,
        Some(35) => {
            return HttpError::Curl(format!("could not establish a secure connection to {host}"));
        }
        Some(60) => return HttpError::Curl(format!("the certificate for {host} did not verify")),
        _ => {}
    }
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

#[cfg(all(unix, any(test, feature = "test")))]
pub fn fake_curl(dir: &std::path::Path, behavior: &str) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;

    let program = dir.join("fake-curl");
    let args = dir.join("args.txt");
    let config = dir.join("config.txt");
    let urls = dir.join("urls.txt");
    let upload = dir.join("upload.bin");
    let script = format!(
        "#!/bin/sh
printf '%s\\n' \"$@\" > '{args}'
head_file=''
out_file=''
data_arg=''
while [ $# -gt 0 ]; do
  case \"$1\" in
    --dump-header) head_file=\"$2\"; shift 2 ;;
    --output) out_file=\"$2\"; shift 2 ;;
    --data-binary) data_arg=\"$2\"; shift 2 ;;
    *) shift ;;
  esac
done
cat > '{config}'
url=\"$(sed -n 's/^url = \"\\(.*\\)\"$/\\1/p' '{config}')\"
printf '%s\\n' \"$url\" >> '{urls}'
if [ -n \"$data_arg\" ]; then cp \"${{data_arg#@}}\" '{upload}'; fi
status='200 OK'
location=''
reply_body=''
exit_code=0
omit_length=0
{behavior}
if [ \"$exit_code\" != 0 ]; then exit \"$exit_code\"; fi
{{
  printf 'HTTP/1.1 %s\\r\\n' \"$status\"
  if [ -n \"$location\" ]; then printf 'Location: %s\\r\\n' \"$location\"; fi
  if [ \"$omit_length\" != 1 ]; then printf 'Content-Length: %s\\r\\n' \"$(printf '%s' \"$reply_body\" | wc -c | tr -d ' ')\"; fi
  printf '\\r\\n'
}} > \"$head_file\"
printf '%s' \"$reply_body\" > \"$out_file\"
",
        args = args.display(),
        config = config.display(),
        urls = urls.display(),
        upload = upload.display(),
        behavior = behavior,
    );
    std::fs::write(&program, script)?;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    Ok(program)
}
