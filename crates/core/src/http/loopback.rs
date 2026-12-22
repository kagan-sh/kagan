use std::fmt::Write as _;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use url::{Host, Url};

use super::message::{
    HttpError, MAX_CHUNK_LINE, MAX_HEAD, Request, Response, cancelled, io_error,
    is_forbidden_control, parse_content_length, parse_head, remaining,
};

const CANCEL_POLL: Duration = Duration::from_millis(50);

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

fn connect(
    url: &Url,
    deadline: Instant,
    connect_timeout: Duration,
) -> Result<TcpStream, HttpError> {
    let addr = loopback_addr(url)?;
    let wait = remaining(deadline)?.min(connect_timeout);
    TcpStream::connect_timeout(&addr, wait).map_err(|error| {
        if error.kind() == io::ErrorKind::ConnectionRefused {
            let host = url.host_str().unwrap_or("localhost");
            HttpError::NotListening(format!("{host}:{}", addr.port()))
        } else if matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ) {
            HttpError::Timeout
        } else {
            io_error(error)
        }
    })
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

struct Reader<'a> {
    inner: BufReader<TcpStream>,
    deadline: Instant,
    stall: Option<Duration>,
    cancel: Option<&'a AtomicBool>,
    last_data: Instant,
}

impl<'a> Reader<'a> {
    fn new(stream: TcpStream, deadline: Instant, request: &'a Request<'_>) -> Self {
        Self {
            inner: BufReader::new(stream),
            deadline,
            stall: request.stall_timeout,
            cancel: request.cancel,
            last_data: Instant::now(),
        }
    }

    fn wait_time(&self) -> Result<Duration, HttpError> {
        let mut wait = remaining(self.deadline)?;
        if let Some(stall) = self.stall {
            let left = stall
                .checked_sub(self.last_data.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or(HttpError::Timeout)?;
            wait = wait.min(left);
        }
        if self.cancel.is_some() {
            wait = wait.min(CANCEL_POLL);
        }
        Ok(wait)
    }

    fn arm(&self) -> Result<(), HttpError> {
        self.inner
            .get_ref()
            .set_read_timeout(Some(self.wait_time()?))
            .map_err(io_error)
    }

    fn timed_out(&self) -> Result<(), HttpError> {
        if cancelled(self.cancel) {
            return Err(HttpError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(HttpError::Timeout);
        }
        if let Some(stall) = self.stall
            && self.last_data.elapsed() >= stall
        {
            return Err(HttpError::Timeout);
        }
        Ok(())
    }

    fn ready(&mut self) -> Result<usize, HttpError> {
        loop {
            self.arm()?;
            match self.inner.fill_buf() {
                Ok(buf) => {
                    let len = buf.len();
                    self.last_data = Instant::now();
                    return Ok(len);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    self.timed_out()?;
                }
                Err(error) => return Err(io_error(error)),
            }
        }
    }

    fn consume(&mut self, take: usize) {
        self.inner.consume(take);
        self.last_data = Instant::now();
    }
}

fn read_line_bytes(
    reader: &mut Reader<'_>,
    limit: &mut usize,
) -> Result<Option<Vec<u8>>, HttpError> {
    let mut line = Vec::new();
    loop {
        let (take, found, chunk) = {
            let available = reader.ready()?;
            let buf = reader.inner.buffer();
            if available == 0 || buf.is_empty() {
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
            (take, found, buf[..take].to_vec())
        };
        *limit -= take;
        line.extend_from_slice(&chunk);
        reader.consume(take);
        if found.is_some() {
            return Ok(Some(line));
        }
    }
}

fn read_head_bytes(reader: &mut Reader<'_>) -> Result<Vec<u8>, HttpError> {
    let mut budget = MAX_HEAD;
    let mut head = Vec::new();
    let mut lines = 0usize;
    loop {
        let line = read_line_bytes(reader, &mut budget)?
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
    reader: &mut Reader<'_>,
    limit: u64,
    headers: &[(String, String)],
    content_length: Option<u64>,
) -> Result<Vec<u8>, HttpError> {
    if content_length.is_some_and(|length| length > limit) {
        return Err(HttpError::TooBig(limit));
    }
    let max = limit.saturating_add(1);
    let mut body = Vec::new();
    if chunked(headers)? {
        read_chunked(reader, max, &mut body)?;
    } else if let Some(length) = content_length {
        read_exact_to(reader, length.min(max), &mut body)?;
    } else {
        read_to_eof(reader, max, &mut body)?;
    }
    if body.len() as u64 > limit {
        return Err(HttpError::TooBig(limit));
    }
    Ok(body)
}

fn read_exact_to(
    reader: &mut Reader<'_>,
    mut need: u64,
    out: &mut Vec<u8>,
) -> Result<(), HttpError> {
    while need > 0 {
        let take = {
            let available = reader.ready()?;
            let buf = reader.inner.buffer();
            if available == 0 || buf.is_empty() {
                return Err(HttpError::Body("reply stopped early".to_owned()));
            }
            let take = buf.len().min(usize::try_from(need).unwrap_or(usize::MAX));
            out.extend_from_slice(&buf[..take]);
            take
        };
        reader.consume(take);
        need -= take as u64;
    }
    Ok(())
}

fn read_to_eof(reader: &mut Reader<'_>, max: u64, out: &mut Vec<u8>) -> Result<(), HttpError> {
    while (out.len() as u64) < max {
        let take = {
            let available = reader.ready()?;
            let buf = reader.inner.buffer();
            if available == 0 || buf.is_empty() {
                return Ok(());
            }
            let remaining = max - out.len() as u64;
            let take = buf
                .len()
                .min(usize::try_from(remaining).unwrap_or(usize::MAX));
            out.extend_from_slice(&buf[..take]);
            take
        };
        reader.consume(take);
    }
    Ok(())
}

fn read_chunked(reader: &mut Reader<'_>, max: u64, out: &mut Vec<u8>) -> Result<(), HttpError> {
    loop {
        if out.len() as u64 >= max {
            return Ok(());
        }
        let mut line_budget = MAX_CHUNK_LINE;
        let line = read_line_bytes(reader, &mut line_budget)?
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
        read_exact_to(reader, want, out)?;
        if want < size || out.len() as u64 >= max {
            return Ok(());
        }
        let mut crlf_budget = 2usize;
        let crlf = read_line_bytes(reader, &mut crlf_budget)?
            .ok_or_else(|| HttpError::Body("reply ended after a chunk".to_owned()))?;
        if crlf != b"\r\n" && crlf != b"\n" {
            return Err(HttpError::Body("chunk is not terminated".to_owned()));
        }
    }
}

fn write_all_cancelled(
    stream: &mut TcpStream,
    bytes: &[u8],
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<(), HttpError> {
    let mut offset = 0;
    while offset < bytes.len() {
        if cancelled(cancel) {
            return Err(HttpError::Cancelled);
        }
        let mut wait = remaining(deadline)?;
        if cancel.is_some() {
            wait = wait.min(CANCEL_POLL);
        }
        stream.set_write_timeout(Some(wait)).map_err(io_error)?;
        match stream.write(&bytes[offset..]) {
            Ok(0) => {
                return Err(io_error(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "write failed",
                )));
            }
            Ok(written) => offset += written,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if cancelled(cancel) {
                    return Err(HttpError::Cancelled);
                }
                if Instant::now() >= deadline {
                    return Err(HttpError::Timeout);
                }
            }
            Err(error) => return Err(io_error(error)),
        }
    }
    Ok(())
}

pub(super) fn request(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
    limit: u64,
) -> Result<Response, HttpError> {
    if cancelled(request.cancel) {
        return Err(HttpError::Cancelled);
    }
    let mut stream = connect(url, deadline, request.connect_timeout)?;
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
    write_all_cancelled(&mut stream, head.as_bytes(), deadline, request.cancel)?;
    if !body.is_empty() {
        write_all_cancelled(&mut stream, body, deadline, request.cancel)?;
    }
    stream.flush().map_err(io_error)?;
    if cancelled(request.cancel) {
        return Err(HttpError::Cancelled);
    }
    let mut reader = Reader::new(stream, deadline, request);
    let bytes = read_head_bytes(&mut reader)?;
    let (status, response_headers) = parse_head(&bytes)?;
    let content_length = parse_content_length(&response_headers)?;
    let body = if matches!(status, 204 | 304) || (100..200).contains(&status) {
        Vec::new()
    } else {
        read_body(&mut reader, limit, &response_headers, content_length)?
    };
    Ok(Response {
        status,
        headers: response_headers,
        content_length,
        body,
        url: url.to_string(),
    })
}
