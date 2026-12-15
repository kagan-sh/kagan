mod curl;

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use url::{Host, Url};

const USER_AGENT: &str = concat!("kagan/", env!("CARGO_PKG_VERSION"));
const MAX_HEAD: usize = 64 * 1024;
const MAX_CHUNK_LINE: usize = 1024;

#[derive(Clone, Copy)]
pub(crate) enum Redirects {
    None,
    Follow {
        max: usize,
        allowed: fn(&Url) -> bool,
    },
}

pub(crate) struct Request<'a> {
    pub(crate) headers: &'a [(&'a str, &'a str)],
    pub(crate) timeout: Duration,
    pub(crate) connect_timeout: Duration,
    pub(crate) limit: u64,
    pub(crate) redirects: Redirects,
}

pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) content_length: Option<u64>,
    pub(crate) body: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum HttpError {
    #[error("invalid request header")]
    InvalidHeader,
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

pub(crate) fn get(initial: &Url, request: &Request<'_>) -> Result<Response, HttpError> {
    let now = Instant::now();
    let deadline = now.checked_add(request.timeout).unwrap_or(now);
    let mut headers = Vec::with_capacity(request.headers.len() + 1);
    headers.push(("User-Agent".to_owned(), USER_AGENT.to_owned()));
    for &(name, value) in request.headers {
        validate_header(name, value)?;
        headers.push((name.to_owned(), value.to_owned()));
    }
    let mut url = initial.clone();
    let mut hops = 0usize;
    loop {
        let response = perform(&url, &headers, request, deadline)?;
        let Some(next) = redirect_target(&url, &response, request.redirects, hops)? else {
            return Ok(response);
        };
        if !same_origin(&url, &next) {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        }
        url = next;
        hops += 1;
    }
}

fn perform(
    url: &Url,
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    match url.scheme() {
        "https" => curl::https_get(url, headers, request, deadline),
        "http" => loopback_get(url, headers, request, deadline),
        _ => Err(HttpError::UnsupportedUrl),
    }
}

fn redirect_target(
    current: &Url,
    response: &Response,
    policy: Redirects,
    hops: usize,
) -> Result<Option<Url>, HttpError> {
    if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Redirects::Follow { max, allowed } = policy else {
        return Ok(None);
    };
    let Some(location) = response.header("location") else {
        return Ok(None);
    };
    if hops >= max {
        return Err(HttpError::Redirect("too many redirects".to_owned()));
    }
    let next = current
        .join(location)
        .map_err(|_| HttpError::Redirect("invalid redirect target".to_owned()))?;
    if !allowed(&next) {
        return Err(HttpError::Redirect(
            "redirect target is not allowed".to_owned(),
        ));
    }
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

fn loopback_get(
    url: &Url,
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
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        request_target(url)?,
        host_header(url)
    );
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(io_error)?;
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

#[cfg(test)]
#[path = "http_test.rs"]
mod http_test;
