#![expect(
    clippy::missing_errors_doc,
    reason = "the HTTP client is internal to kagan; errors are the typed HttpError callers match"
)]

mod curl;

use std::fmt::Write as _;
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sha2::Digest as _;
use url::{Host, Url};

const USER_AGENT: &str = concat!("kagan/", env!("CARGO_PKG_VERSION"));
const MAX_HEAD: usize = 64 * 1024;
const MAX_CHUNK_LINE: usize = 1024;

pub type RedirectCheck = dyn Fn(&Url, &str) -> bool;

pub enum Redirects {
    None,
    Follow {
        max: usize,
        allowed: Box<RedirectCheck>,
    },
}

pub struct Request<'a> {
    pub headers: &'a [(&'a str, &'a str)],
    pub method: &'a str,
    pub body: &'a [u8],
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub limit: u64,
    pub redirects: Redirects,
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
    TooBig,
    #[error("curl: {0}")]
    Curl(String),
    #[error("download cancelled")]
    Cancelled,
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
    let mut hops = 0usize;
    loop {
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
        if !same_origin(&url, &next) {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        }
        if let Redirects::Follow { allowed, .. } = &request.redirects
            && !allowed(&next, &method)
        {
            return Err(HttpError::Redirect(
                "redirect target is not allowed".to_owned(),
            ));
        }
        url = next;
        hops += 1;
    }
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
        "http" => loopback_request(url, method, body, headers, request, deadline),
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

fn loopback_addr(url: &Url) -> Result<SocketAddr, HttpError> {
    let ip = match url.host() {
        Some(Host::Ipv4(ip)) if ip.is_loopback() => IpAddr::V4(ip),
        Some(Host::Ipv6(ip)) if ip.is_loopback() => IpAddr::V6(ip),
        Some(Host::Domain("localhost")) => IpAddr::V4(Ipv4Addr::LOCALHOST),
        _ => return Err(HttpError::UnsupportedUrl),
    };
    let port = url
        .port_or_known_default()
        .ok_or(HttpError::UnsupportedUrl)?;
    Ok(SocketAddr::new(ip, port))
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    url.port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

fn request_target(url: &Url) -> Result<String, HttpError> {
    let mut target = url.path().to_owned();
    if target.is_empty() {
        target.push('/');
    }
    if let Some(query) = url.query() {
        target.push('?');
        target.push_str(query);
    }
    if target.bytes().any(is_forbidden_control) {
        return Err(HttpError::UnsupportedUrl);
    }
    Ok(target)
}

fn loopback_request(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    let addr = loopback_addr(url)?;
    let connect_timeout = remaining(deadline)?.min(request.connect_timeout);
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout).map_err(io_error)?;
    stream
        .set_write_timeout(Some(remaining(deadline)?))
        .map_err(io_error)?;
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        request_target(url)?,
        host_header(url)
    );
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    if !body.is_empty() {
        let _ = write!(head, "Content-Length: {}\r\n", body.len());
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(io_error)?;
    if !body.is_empty() {
        stream.write_all(body).map_err(io_error)?;
    }
    stream.flush().map_err(io_error)?;
    let mut reader = BufReader::new(stream);
    let bytes = read_head_bytes(&mut reader, deadline)?;
    let (status, response_headers) = parse_head(&bytes)?;
    let content_length = parse_content_length(&response_headers)?;
    let body = if matches!(status, 204 | 304) || (100..200).contains(&status) {
        Vec::new()
    } else {
        read_body(
            &mut reader,
            deadline,
            request.limit,
            &response_headers,
            content_length,
        )?
    };
    Ok(Response {
        status,
        headers: response_headers,
        content_length,
        body,
        url: url.to_string(),
    })
}

fn arm_read(stream: &TcpStream, deadline: Instant) -> Result<(), HttpError> {
    stream
        .set_read_timeout(Some(remaining(deadline)?))
        .map_err(io_error)
}

fn read_line_bytes(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
    limit: &mut usize,
) -> Result<Option<Vec<u8>>, HttpError> {
    let mut line = Vec::new();
    loop {
        arm_read(reader.get_ref(), deadline)?;
        let buf = reader.fill_buf().map_err(io_error)?;
        if buf.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(HttpError::Malformed("reply ended inside a line".to_owned()));
        }
        let found = buf.iter().position(|&byte| byte == b'\n');
        let take = found.map_or(buf.len(), |index| index + 1);
        if take > *limit {
            return Err(HttpError::Malformed("reply line is too long".to_owned()));
        }
        *limit -= take;
        line.extend_from_slice(&buf[..take]);
        reader.consume(take);
        if found.is_some() {
            return Ok(Some(line));
        }
    }
}

fn read_head_bytes(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
) -> Result<Vec<u8>, HttpError> {
    let mut budget = MAX_HEAD;
    let mut head = Vec::new();
    let mut lines = 0usize;
    loop {
        let line = read_line_bytes(reader, deadline, &mut budget)?
            .ok_or_else(|| HttpError::Malformed("reply ended before its headers".to_owned()))?;
        let blank = line == b"\r\n" || line == b"\n";
        if blank {
            if lines == 0 {
                return Err(HttpError::Malformed("reply has no status line".to_owned()));
            }
            break;
        }
        head.extend_from_slice(&line);
        lines += 1;
    }
    Ok(head)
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

fn chunked(headers: &[(String, String)]) -> Result<bool, HttpError> {
    let mut last = None;
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("transfer-encoding") {
            continue;
        }
        for token in value.split(',') {
            let token = token.trim();
            if !token.is_empty() {
                last = Some(token);
            }
        }
    }
    match last {
        None => Ok(false),
        Some(token) if token.eq_ignore_ascii_case("chunked") => Ok(true),
        Some(_) => Err(HttpError::Malformed(
            "unsupported transfer encoding".to_owned(),
        )),
    }
}

fn read_body(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
    limit: u64,
    headers: &[(String, String)],
    content_length: Option<u64>,
) -> Result<Vec<u8>, HttpError> {
    let max = limit.saturating_add(1);
    let mut body = Vec::new();
    if chunked(headers)? {
        read_chunked(reader, deadline, max, &mut body)?;
    } else if let Some(length) = content_length {
        read_exact_to(reader, deadline, length.min(max), &mut body)?;
    } else {
        read_to_eof(reader, deadline, max, &mut body)?;
    }
    Ok(body)
}

fn read_exact_to(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
    mut need: u64,
    out: &mut Vec<u8>,
) -> Result<(), HttpError> {
    while need > 0 {
        arm_read(reader.get_ref(), deadline)?;
        let buf = reader.fill_buf().map_err(io_error)?;
        if buf.is_empty() {
            return Err(HttpError::Body("reply stopped early".to_owned()));
        }
        let take = buf.len().min(usize::try_from(need).unwrap_or(usize::MAX));
        out.extend_from_slice(&buf[..take]);
        reader.consume(take);
        need -= take as u64;
    }
    Ok(())
}

fn read_to_eof(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
    max: u64,
    out: &mut Vec<u8>,
) -> Result<(), HttpError> {
    while (out.len() as u64) < max {
        arm_read(reader.get_ref(), deadline)?;
        let buf = reader.fill_buf().map_err(io_error)?;
        if buf.is_empty() {
            return Ok(());
        }
        let remaining = max - out.len() as u64;
        let take = buf
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        out.extend_from_slice(&buf[..take]);
        reader.consume(take);
    }
    Ok(())
}

fn read_chunked(
    reader: &mut BufReader<TcpStream>,
    deadline: Instant,
    max: u64,
    out: &mut Vec<u8>,
) -> Result<(), HttpError> {
    loop {
        if out.len() as u64 >= max {
            return Ok(());
        }
        let mut line_budget = MAX_CHUNK_LINE;
        let line = read_line_bytes(reader, deadline, &mut line_budget)?
            .ok_or_else(|| HttpError::Body("reply ended in a chunk size".to_owned()))?;
        let text = std::str::from_utf8(&line)
            .map_err(|_| HttpError::Body("chunk size is not text".to_owned()))?;
        let size_text = text.trim().split(';').next().map_or_default(str::trim);
        let size = u64::from_str_radix(size_text, 16)
            .map_err(|_| HttpError::Body("chunk size is not valid".to_owned()))?;
        if size == 0 {
            return Ok(());
        }
        let remaining = max.saturating_sub(out.len() as u64);
        let want = size.min(remaining);
        read_exact_to(reader, deadline, want, out)?;
        if want < size || out.len() as u64 >= max {
            return Ok(());
        }
        let mut crlf_budget = 2usize;
        let crlf = read_line_bytes(reader, deadline, &mut crlf_budget)?
            .ok_or_else(|| HttpError::Body("reply ended after a chunk".to_owned()))?;
        if crlf != b"\r\n" && crlf != b"\n" {
            return Err(HttpError::Body("chunk is not terminated".to_owned()));
        }
    }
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
) -> Result<DownloadHop, HttpError> {
    match url.scheme() {
        "https" => {
            let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
            let (status, headers, content_length) =
                curl::https_download_to(url, headers, request, deadline, body_file.path(), cancel)?;
            Ok(DownloadHop {
                status,
                headers,
                content_length,
                body: DownloadBody::File(body_file),
            })
        }
        "http" => {
            let response = loopback_request(url, "GET", &[], headers, request, deadline)?;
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
            return Err(HttpError::TooBig);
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
    let mut hops = 0usize;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        let hop = download_hop(&url, &headers, request, deadline, cancel)?;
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
            if let Redirects::Follow { allowed, .. } = &request.redirects
                && !allowed(&next, "GET")
            {
                return Err(HttpError::Redirect(
                    "redirect target is not allowed".to_owned(),
                ));
            }
            url = next;
            hops += 1;
            continue;
        }
        if hop
            .content_length
            .is_some_and(|length| length > request.limit)
        {
            return Err(HttpError::TooBig);
        }
        let (bytes, sha256) = stream_download(hop.body, request.limit, cancel, &mut sink)?;
        return Ok(DownloadOutcome {
            status: hop.status,
            url: url.to_string(),
            bytes,
            sha256,
        });
    }
}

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

#[cfg(test)]
#[path = "http_test.rs"]
mod http_test;
