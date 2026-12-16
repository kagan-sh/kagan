#![expect(
    clippy::missing_errors_doc,
    reason = "the HTTP client is internal to kagan; errors are the typed HttpError callers match"
)]

mod curl;
mod loopback;

use std::fmt::Write as _;
use std::io::{self, Read as _, Seek as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sha2::Digest as _;
use url::Url;

const USER_AGENT: &str = concat!("kagan/", env!("CARGO_PKG_VERSION"));
const MAX_HEAD: usize = 64 * 1024;
const MAX_CHUNK_LINE: usize = 1024;

pub type RedirectCheck = dyn Fn(&Url, &str) -> bool;
pub type RedirectLimit = dyn Fn(&Url) -> Result<u64, String>;

pub enum Redirects {
    None,
    Follow {
        max: usize,
        allowed: Box<RedirectCheck>,
        limit: Option<Box<RedirectLimit>>,
    },
}

pub struct Request<'a> {
    pub headers: &'a [(&'a str, &'a str)],
    pub method: &'a str,
    pub body: &'a [u8],
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub stall_timeout: Option<Duration>,
    pub limit: u64,
    pub redirects: Redirects,
    pub cancel: Option<&'a AtomicBool>,
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub content_length: Option<u64>,
    pub body: Vec<u8>,
    pub url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("invalid request header")]
    InvalidHeader,
    #[error("invalid HTTP method")]
    InvalidMethod,
    #[error("unsupported URL")]
    UnsupportedUrl,
    #[error("{0}")]
    Redirect(String),
    #[error("the request timed out")]
    Timeout,
    #[error("{0}")]
    Malformed(String),
    #[error("{0}")]
    Body(String),
    #[error("reply is too large")]
    TooBig(u64),
    #[error("curl: {0}")]
    Curl(String),
    #[error("download cancelled")]
    Cancelled,
    #[error("download failed with HTTP {0}")]
    Status(u16),
    #[error("{0}")]
    Sink(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub fn get(initial: &Url, request: &Request<'_>) -> Result<Response, HttpError> {
    let now = Instant::now();
    let deadline = now.checked_add(request.timeout).unwrap_or(now);
    if !valid_method(request.method) {
        return Err(HttpError::InvalidMethod);
    }
    let mut method = request.method.to_owned();
    let mut body = request.body.to_vec();
    let default_agent = !request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"));
    let mut headers = Vec::with_capacity(request.headers.len() + usize::from(default_agent));
    if default_agent {
        headers.push(("User-Agent".to_owned(), USER_AGENT.to_owned()));
    }
    for &(name, value) in request.headers {
        validate_header(name, value)?;
        headers.push((name.to_owned(), value.to_owned()));
    }
    let mut url = initial.clone();
    let mut hops = 0usize;
    loop {
        if cancelled(request.cancel) {
            return Err(HttpError::Cancelled);
        }
        let response = perform(&url, &method, &body, &headers, request, deadline)?;
        let Some(next) = redirect_target(&url, &response, &request.redirects, hops)? else {
            let mut response = response;
            response.url = url.to_string();
            return Ok(response);
        };
        let status = response.status;
        if ((status == 301 || status == 302) && method == "POST")
            || (status == 303 && method != "HEAD")
        {
            "GET".clone_into(&mut method);
            body.clear();
            headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("content-length")
                    && !name.eq_ignore_ascii_case("content-type")
            });
        }
        if let Redirects::Follow { allowed, .. } = &request.redirects
            && !allowed(&next, &method)
        {
            return Err(HttpError::Redirect(
                "redirect target is not allowed".to_owned(),
            ));
        }
        check_redirect(
            &url,
            &next,
            &method,
            headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("authorization")),
            has_caller_headers(&headers, default_agent),
        )?;
        url = next;
        hops += 1;
    }
}

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
}

fn has_caller_headers(headers: &[(String, String)], default_agent: bool) -> bool {
    headers.len() > usize::from(default_agent)
}

fn check_redirect(
    current: &Url,
    next: &Url,
    method: &str,
    has_authorization: bool,
    has_caller_headers: bool,
) -> Result<(), HttpError> {
    if current.scheme() == "https" && next.scheme() != "https" {
        return Err(HttpError::Redirect(format!(
            "redirect from {current} to {next} refused because it is an HTTPS downgrade"
        )));
    }
    let cross_origin = !same_origin(current, next);
    if method != "GET" && cross_origin {
        return Err(HttpError::Redirect(format!(
            "cross-origin redirect from {current} to {next} refused because it would replay a {method} request"
        )));
    }
    if cross_origin && has_authorization {
        return Err(HttpError::Redirect(format!(
            "cross-origin redirect from {current} to {next} refused because the request carries Authorization"
        )));
    }
    if cross_origin && has_caller_headers {
        return Err(HttpError::Redirect(format!(
            "cross-origin redirect from {current} to {next} refused because caller-supplied request headers would be replayed"
        )));
    }
    Ok(())
}

fn valid_method(method: &str) -> bool {
    !method.is_empty()
        && method
            .bytes()
            .all(|byte| is_token_byte(byte) && !byte.is_ascii_lowercase())
}

fn perform(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    match url.scheme() {
        "https" => curl::https_get(url, method, body, headers, request, deadline),
        "http" => loopback::request(url, method, body, headers, request, deadline, request.limit),
        _ => Err(HttpError::UnsupportedUrl),
    }
}

fn redirect_target(
    current: &Url,
    response: &Response,
    policy: &Redirects,
    hops: usize,
) -> Result<Option<Url>, HttpError> {
    if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Redirects::Follow { max, .. } = policy else {
        return Ok(None);
    };
    let Some(location) = response.header("location") else {
        return Ok(None);
    };
    if hops >= *max {
        return Err(HttpError::Redirect("too many redirects".to_owned()));
    }
    let next = current
        .join(location)
        .map_err(|_| HttpError::Redirect("invalid redirect target".to_owned()))?;
    Ok(Some(next))
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

fn validate_header(name: &str, value: &str) -> Result<(), HttpError> {
    if name.is_empty() || !name.bytes().all(is_token_byte) {
        return Err(HttpError::InvalidHeader);
    }
    if value.bytes().any(is_forbidden_control) {
        return Err(HttpError::InvalidHeader);
    }
    Ok(())
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn is_forbidden_control(byte: u8) -> bool {
    byte < 0x20 || byte == 0x7f
}

fn remaining(deadline: Instant) -> Result<Duration, HttpError> {
    let now = Instant::now();
    deadline
        .checked_duration_since(now)
        .filter(|left| !left.is_zero())
        .ok_or(HttpError::Timeout)
}

fn io_error(error: io::Error) -> HttpError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => HttpError::Timeout,
        _ => HttpError::Io(error),
    }
}

fn parse_head(bytes: &[u8]) -> Result<(u16, Vec<(String, String)>), HttpError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| HttpError::Malformed("reply head is not text".to_owned()))?;
    let mut status = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with("HTTP/") {
            let code = line
                .split_whitespace()
                .nth(1)
                .and_then(|code| code.parse::<u16>().ok())
                .ok_or_else(|| HttpError::Malformed("reply status line is not valid".to_owned()))?;
            status = Some(code);
            headers.clear();
            continue;
        }
        if status.is_none() {
            return Err(HttpError::Malformed("reply has no status line".to_owned()));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::Malformed("reply header is not valid".to_owned()));
        };
        if name.is_empty() || !name.bytes().all(is_token_byte) {
            return Err(HttpError::Malformed(
                "reply header name is not valid".to_owned(),
            ));
        }
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let status =
        status.ok_or_else(|| HttpError::Malformed("reply has no status line".to_owned()))?;
    Ok((status, headers))
}

fn parse_content_length(headers: &[(String, String)]) -> Result<Option<u64>, HttpError> {
    let mut length = None;
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        for part in value.split(',') {
            let parsed = part
                .trim()
                .parse::<u64>()
                .map_err(|_| HttpError::Malformed("content length is not valid".to_owned()))?;
            match length {
                None => length = Some(parsed),
                Some(previous) if previous == parsed => {}
                Some(_) => {
                    return Err(HttpError::Malformed("content lengths disagree".to_owned()));
                }
            }
        }
    }
    Ok(length)
}

enum DownloadBody {
    File(tempfile::NamedTempFile),
    Bytes(Vec<u8>),
}

struct DownloadHop {
    status: u16,
    headers: Vec<(String, String)>,
    content_length: Option<u64>,
    body: DownloadBody,
}

fn download_hop(
    url: &Url,
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
    cancel: &AtomicBool,
    limit: u64,
) -> Result<DownloadHop, HttpError> {
    match url.scheme() {
        "https" => {
            let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
            let (status, headers, content_length) = curl::https_download_to(
                url,
                headers,
                request,
                deadline,
                body_file.path(),
                cancel,
                limit,
            )?;
            Ok(DownloadHop {
                status,
                headers,
                content_length,
                body: DownloadBody::File(body_file),
            })
        }
        "http" => {
            let response = loopback::request(url, "GET", &[], headers, request, deadline, limit)?;
            Ok(DownloadHop {
                status: response.status,
                headers: response.headers,
                content_length: response.content_length,
                body: DownloadBody::Bytes(response.body),
            })
        }
        _ => Err(HttpError::UnsupportedUrl),
    }
}

fn stream_download(
    body: DownloadBody,
    limit: u64,
    cancel: &AtomicBool,
    sink: &mut impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(u64, String), HttpError> {
    let mut hasher = sha2::Sha256::new();
    let mut bytes = 0u64;
    let mut write = |chunk: &[u8]| -> Result<(), HttpError> {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        bytes += chunk.len() as u64;
        if bytes > limit {
            return Err(HttpError::TooBig(limit));
        }
        hasher.update(chunk);
        sink(chunk).map_err(HttpError::Sink)
    };
    match body {
        DownloadBody::File(mut body_file) => {
            let mut buffer = vec![0u8; 65536];
            let file = body_file.as_file_mut();
            file.seek(std::io::SeekFrom::Start(0))
                .map_err(HttpError::Io)?;
            loop {
                let read = file.read(&mut buffer).map_err(HttpError::Io)?;
                if read == 0 {
                    break;
                }
                write(&buffer[..read])?;
            }
        }
        DownloadBody::Bytes(body) => {
            for chunk in body.chunks(65536) {
                write(chunk)?;
            }
        }
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok((bytes, hex(&digest)))
}

pub fn download(
    initial: &Url,
    request: &Request<'_>,
    cancel: &AtomicBool,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<DownloadOutcome, HttpError> {
    let now = Instant::now();
    let deadline = now.checked_add(request.timeout).unwrap_or(now);
    if request.method != "GET" {
        return Err(HttpError::InvalidMethod);
    }
    let mut headers = Vec::with_capacity(request.headers.len() + 1);
    if !request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
    {
        headers.push(("User-Agent".to_owned(), USER_AGENT.to_owned()));
    }
    for &(name, value) in request.headers {
        validate_header(name, value)?;
        headers.push((name.to_owned(), value.to_owned()));
    }
    let mut url = initial.clone();
    let mut limit = request.limit;
    let mut hops = 0usize;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let hop = download_hop(&url, &headers, request, deadline, cancel, limit)?;
        if matches!(hop.status, 301 | 302 | 303 | 307 | 308) {
            let response = Response {
                status: hop.status,
                headers: hop.headers,
                content_length: hop.content_length,
                body: Vec::new(),
                url: url.to_string(),
            };
            let Some(next) = redirect_target(&url, &response, &request.redirects, hops)? else {
                return Err(HttpError::Redirect(
                    "redirect has no Location header".to_owned(),
                ));
            };
            if let Redirects::Follow {
                allowed,
                limit: cap,
                ..
            } = &request.redirects
            {
                if !allowed(&next, "GET") {
                    return Err(HttpError::Redirect(
                        "redirect target is not allowed".to_owned(),
                    ));
                }
                if let Some(cap) = cap {
                    let grant = cap(&next).map_err(HttpError::Redirect)?;
                    limit = limit.min(grant);
                }
            }
            check_redirect(&url, &next, "GET", false, false)?;
            url = next;
            hops += 1;
            continue;
        }
        if !(200..300).contains(&hop.status) {
            return Err(HttpError::Status(hop.status));
        }
        if hop.content_length.is_some_and(|length| length > limit) {
            return Err(HttpError::TooBig(limit));
        }
        let (bytes, sha256) = stream_download(hop.body, limit, cancel, &mut sink)?;
        return Ok(DownloadOutcome {
            status: hop.status,
            url: url.to_string(),
            bytes,
            sha256,
        });
    }
}

#[derive(Debug)]
pub struct DownloadOutcome {
    pub status: u16,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(any(test, feature = "test"))]
pub fn with_test_curl<R>(program: &std::path::Path, body: impl FnOnce() -> R) -> R {
    curl::with_test_program(program, body)
}

#[cfg(test)]
#[path = "http_test.rs"]
mod http_test;
