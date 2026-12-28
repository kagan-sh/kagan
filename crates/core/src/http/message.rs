use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use url::Url;

pub(super) const MAX_HEAD: usize = 64 * 1024;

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
    pub cancel: Option<Arc<AtomicBool>>,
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
    Resolve(String),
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

#[must_use]
pub fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

pub(super) fn is_forbidden_control(byte: u8) -> bool {
    byte < 0x20 || byte == 0x7f
}

pub(super) fn validate_header(name: &str, value: &str) -> Result<(), HttpError> {
    if name.is_empty() || !name.bytes().all(is_token_byte) {
        return Err(HttpError::InvalidHeader);
    }
    if value.bytes().any(is_forbidden_control) {
        return Err(HttpError::InvalidHeader);
    }
    Ok(())
}

pub(super) fn check_redirect(
    current: &Url,
    next: &Url,
    method: &str,
    has_authorization: bool,
    has_caller_headers: bool,
) -> Result<(), HttpError> {
    let from = current.to_string();
    let to = next.to_string();
    if current.scheme() == "https" && next.scheme() != "https" {
        return Err(HttpError::Redirect(RedirectRefused::Downgrade { from, to }));
    }
    let cross_origin = !same_origin(current, next);
    if method != "GET" && cross_origin {
        return Err(HttpError::Redirect(RedirectRefused::CrossOriginWrite {
            from,
            to,
            method: method.to_owned(),
        }));
    }
    if cross_origin && has_authorization {
        return Err(HttpError::Redirect(RedirectRefused::Authorization {
            from,
            to,
        }));
    }
    if cross_origin && has_caller_headers {
        return Err(HttpError::Redirect(RedirectRefused::Headers { from, to }));
    }
    Ok(())
}

pub(super) fn redirect_target(
    current: &Url,
    status: u16,
    location: Option<&str>,
    policy: &Redirects,
    hops: usize,
) -> Result<Option<Url>, HttpError> {
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Redirects::Follow { max, .. } = policy else {
        return Ok(None);
    };
    let Some(location) = location else {
        return Ok(None);
    };
    if hops >= *max {
        return Err(HttpError::Redirect(RedirectRefused::TooMany));
    }
    let next = current
        .join(location)
        .map_err(|_| HttpError::Redirect(RedirectRefused::Invalid))?;
    Ok(Some(next))
}

pub(super) fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

pub(super) fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
}
