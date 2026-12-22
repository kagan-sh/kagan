use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use url::Url;

pub(super) const MAX_HEAD: usize = 64 * 1024;

pub(super) const MAX_CHUNK_LINE: usize = 1024;

pub type RedirectCheck = dyn Fn(&Url, &str) -> bool;

pub type Resolver<'a> = dyn Fn(&Url) -> Result<SocketAddr, String> + Sync + 'a;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proxy {
    System,
    Refuse,
}

#[derive(Debug, thiserror::Error)]
pub enum RedirectRefused {
    #[error("redirect from {from} to {to} refused because it is an HTTPS downgrade")]
    Downgrade { from: String, to: String },
    #[error(
        "cross-origin redirect from {from} to {to} refused because it would replay a {method} request"
    )]
    CrossOriginWrite {
        from: String,
        to: String,
        method: String,
    },
    #[error(
        "cross-origin redirect from {from} to {to} refused because the request carries Authorization"
    )]
    Authorization { from: String, to: String },
    #[error(
        "cross-origin redirect from {from} to {to} refused because caller-supplied request headers would be replayed"
    )]
    Headers { from: String, to: String },
    #[error("too many redirects")]
    TooMany,
    #[error("invalid redirect target")]
    Invalid,
    #[error("redirect target is not allowed")]
    NotAllowed,
    #[error("redirect has no Location header")]
    MissingLocation,
}

pub enum Redirects {
    None,
    Follow {
        max: usize,
        allowed: Box<RedirectCheck>,
    },
}

impl std::fmt::Debug for Redirects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Follow { max, .. } => f
                .debug_struct("Follow")
                .field("max", max)
                .finish_non_exhaustive(),
        }
    }
}

impl std::fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("timeout", &self.timeout)
            .field("limit", &self.limit)
            .field("proxy", &self.proxy)
            .finish_non_exhaustive()
    }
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
    pub proxy: Proxy,
    pub resolve: Option<&'a Resolver<'a>>,
}

#[derive(Debug)]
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
    Redirect(#[from] RedirectRefused),
    #[error("the request timed out")]
    Timeout,
    #[error("{0}")]
    Malformed(String),
    #[error("{0}")]
    Body(String),
    #[error("reply is too large")]
    TooBig(u64),
    #[error("{0}")]
    Curl(String),
    #[error("{0}")]
    Resolve(String),
    #[error("kagan needs curl to reach HTTPS; install curl")]
    MissingCurl,
    #[error("download cancelled")]
    Cancelled,
    #[error("download failed with HTTP {0}")]
    Status(u16),
    #[error("{0}")]
    Sink(String),
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("nothing is listening on {0}")]
    NotListening(String),
}

impl Response {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[must_use]
pub fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

pub(super) fn is_forbidden_control(byte: u8) -> bool {
    byte < 0x20 || byte == 0x7f
}

pub(super) fn remaining(deadline: Instant) -> Result<Duration, HttpError> {
    let now = Instant::now();
    deadline
        .checked_duration_since(now)
        .filter(|left| !left.is_zero())
        .ok_or(HttpError::Timeout)
}

pub(super) fn io_error(error: io::Error) -> HttpError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => HttpError::Timeout,
        _ => HttpError::Io(error),
    }
}

pub(super) fn parse_head(bytes: &[u8]) -> Result<(u16, Vec<(String, String)>), HttpError> {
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

pub(super) fn parse_content_length(headers: &[(String, String)]) -> Result<Option<u64>, HttpError> {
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

pub(super) fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
}
