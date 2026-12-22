#![expect(
    clippy::missing_errors_doc,
    reason = "the HTTP client is internal to kagan; errors are the typed HttpError callers match"
)]

mod curl;
mod loopback;
mod message;

use std::io::{Read as _, Seek as _};
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use sha2::Digest as _;
use url::Url;

pub use message::{
    HttpError, Proxy, RedirectCheck, RedirectRefused, Redirects, Request, Resolver, Response,
    is_token_byte,
};
use message::{cancelled, is_forbidden_control};

const USER_AGENT: &str = concat!("kagan/", env!("CARGO_PKG_VERSION"));

pub type RedirectLimit = dyn Fn(&Url) -> Result<u64, String>;

pub fn get(initial: &Url, request: &Request<'_>) -> Result<Response, HttpError> {
    let now = Instant::now();
    let deadline = now.checked_add(request.timeout).unwrap_or(now);
    if !valid_method(request.method) {
        return Err(HttpError::InvalidMethod);
    }
    let mut method = request.method.to_owned();
    let mut body = request.body.to_vec();
    let (mut headers, default_agent) = request_headers(request)?;
    let mut url = initial.clone();
    let mut hops = 0usize;
    loop {
        if cancelled(request.cancel) {
            return Err(HttpError::Cancelled);
        }
        let response = match perform(&url, &method, &body, &headers, request, deadline) {
            Ok(response) => response,
            Err(HttpError::Resolve(_)) if hops > 0 => {
                return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
            }
            Err(error) => return Err(error),
        };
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
            return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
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

fn has_caller_headers(headers: &[(String, String)], default_agent: bool) -> bool {
    headers.len() > usize::from(default_agent)
}

fn request_headers(request: &Request<'_>) -> Result<(Vec<(String, String)>, bool), HttpError> {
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
    Ok((headers, default_agent))
}

fn check_redirect(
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

fn valid_method(method: &str) -> bool {
    matches!(method, "GET" | "POST")
}

fn resolve(url: &Url, request: &Request<'_>) -> Result<Option<SocketAddr>, HttpError> {
    request
        .resolve
        .map(|resolve| resolve(url).map_err(HttpError::Resolve))
        .transpose()
}

fn perform(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
    deadline: Instant,
) -> Result<Response, HttpError> {
    let address = resolve(url, request)?;
    match url.scheme() {
        "https" => curl::https_get(url, method, body, headers, request, deadline, address),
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
        return Err(HttpError::Redirect(RedirectRefused::TooMany));
    }
    let next = current
        .join(location)
        .map_err(|_| HttpError::Redirect(RedirectRefused::Invalid))?;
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
    limit: u64,
) -> Result<DownloadHop, HttpError> {
    let address = resolve(url, request)?;
    match url.scheme() {
        "https" => {
            let body_file = tempfile::NamedTempFile::new().map_err(HttpError::Io)?;
            let (status, headers, content_length) = curl::https_download_to(
                url,
                headers,
                request,
                deadline,
                body_file.path(),
                limit,
                address,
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
    cancel: Option<&AtomicBool>,
    sink: &mut impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(u64, String), HttpError> {
    let mut hasher = sha2::Sha256::new();
    let mut bytes = 0u64;
    let mut write = |chunk: &[u8]| -> Result<(), HttpError> {
        if cancelled(cancel) {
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
    Ok((bytes, kg_domain::hex::encode(&digest)))
}

pub fn download(
    initial: &Url,
    request: &Request<'_>,
    redirect_limit: Option<&RedirectLimit>,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<DownloadOutcome, HttpError> {
    let now = Instant::now();
    let deadline = now.checked_add(request.timeout).unwrap_or(now);
    if request.method != "GET" {
        return Err(HttpError::InvalidMethod);
    }
    let (headers, _) = request_headers(request)?;
    let mut url = initial.clone();
    let mut limit = request.limit;
    let mut hops = 0usize;
    loop {
        if cancelled(request.cancel) {
            return Err(HttpError::Cancelled);
        }
        let hop = match download_hop(&url, &headers, request, deadline, limit) {
            Ok(hop) => hop,
            Err(HttpError::Resolve(_)) if hops > 0 => {
                return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
            }
            Err(error) => return Err(error),
        };
        if matches!(hop.status, 301 | 302 | 303 | 307 | 308) {
            let response = Response {
                status: hop.status,
                headers: hop.headers,
                content_length: hop.content_length,
                body: Vec::new(),
                url: url.to_string(),
            };
            let Some(next) = redirect_target(&url, &response, &request.redirects, hops)? else {
                return Err(HttpError::Redirect(RedirectRefused::MissingLocation));
            };
            if let Redirects::Follow { allowed, .. } = &request.redirects
                && !allowed(&next, "GET")
            {
                return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
            }
            if let Some(cap) = redirect_limit {
                let grant =
                    cap(&next).map_err(|_| HttpError::Redirect(RedirectRefused::NotAllowed))?;
                limit = limit.min(grant);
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
        let (bytes, sha256) = stream_download(hop.body, limit, request.cancel, &mut sink)?;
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

#[cfg(all(unix, any(test, feature = "test")))]
pub use curl::fake_curl;

#[cfg(any(test, feature = "test"))]
pub fn with_test_curl<R>(program: &std::path::Path, body: impl FnOnce() -> R) -> R {
    curl::with_test_program(program, body)
}

#[cfg(test)]
#[path = "http_test.rs"]
mod http_test;
