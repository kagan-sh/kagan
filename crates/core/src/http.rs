#![expect(
    clippy::missing_errors_doc,
    reason = "the HTTP client is internal to kagan; errors are the typed HttpError callers match"
)]

mod message;

#[cfg(any(test, feature = "test"))]
use std::cell::RefCell;
use std::fmt;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
#[cfg(any(test, feature = "test"))]
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use sha2::Digest as _;
use ureq::Agent;
use ureq::config::Config;
use ureq::http::Request as UreqRequest;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver as UreqResolver};
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout,
    RustlsConnector, Transport,
};
use url::Url;

pub use message::{
    HttpError, Proxy, RedirectCheck, RedirectRefused, Redirects, Request, Resolver, Response,
    is_token_byte,
};
use message::{MAX_HEAD, cancelled, check_redirect, redirect_target, validate_header};

const USER_AGENT: &str = concat!("kagan/", env!("CARGO_PKG_VERSION"));
const POLL: Duration = Duration::from_millis(50);

pub type RedirectLimit = dyn Fn(&Url) -> Result<u64, String>;

pub fn get(initial: &Url, request: &Request<'_>) -> Result<Response, HttpError> {
    if !matches!(request.method, "GET" | "POST") {
        return Err(HttpError::InvalidMethod);
    }
    let (mut headers, _) = request_headers(request)?;
    let mut method = request.method.to_owned();
    let mut body = request.body.to_vec();
    let mut url = initial.clone();
    let mut hops = 0usize;
    loop {
        if cancelled(request.cancel.as_deref()) {
            return Err(HttpError::Cancelled);
        }
        let hop = match send_hop(&url, &method, &body, &headers, request) {
            Ok(hop) => hop,
            Err(HttpError::Resolve(_)) if hops > 0 => {
                return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
            }
            Err(error) => return Err(error),
        };
        let location = header_value(&hop.headers, "location");
        let Some(next) = redirect_target(
            &url,
            hop.status,
            location.as_deref(),
            &request.redirects,
            hops,
        )?
        else {
            let content_length = hop.content_length;
            let mut response_body = Vec::new();
            stream_body(
                hop.body,
                &url,
                request.limit,
                request.cancel.as_deref(),
                &mut |chunk| {
                    response_body.extend_from_slice(chunk);
                    Ok(())
                },
            )?;
            return Ok(Response {
                status: hop.status,
                headers: hop.headers,
                content_length,
                body: response_body,
                url: url.to_string(),
            });
        };
        let status = hop.status;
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
            has_caller_headers(&headers, request),
        )?;
        url = next;
        hops += 1;
    }
}

pub fn download(
    initial: &Url,
    request: &Request<'_>,
    redirect_limit: Option<&RedirectLimit>,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<DownloadOutcome, HttpError> {
    if request.method != "GET" {
        return Err(HttpError::InvalidMethod);
    }
    let (headers, _) = request_headers(request)?;
    let mut url = initial.clone();
    let mut limit = request.limit;
    let mut hops = 0usize;
    loop {
        if cancelled(request.cancel.as_deref()) {
            return Err(HttpError::Cancelled);
        }
        let hop = match send_hop(&url, "GET", &[], &headers, request) {
            Ok(hop) => hop,
            Err(HttpError::Resolve(_)) if hops > 0 => {
                return Err(HttpError::Redirect(RedirectRefused::NotAllowed));
            }
            Err(error) => return Err(error),
        };
        let location = header_value(&hop.headers, "location");
        if matches!(hop.status, 301 | 302 | 303 | 307 | 308) {
            let Some(next) = redirect_target(
                &url,
                hop.status,
                location.as_deref(),
                &request.redirects,
                hops,
            )?
            else {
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
            check_redirect(
                &url,
                &next,
                "GET",
                headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("authorization")),
                has_caller_headers(&headers, request),
            )?;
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
        let (bytes, sha256) =
            stream_body(hop.body, &url, limit, request.cancel.as_deref(), &mut sink)?;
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

fn has_caller_headers(headers: &[(String, String)], request: &Request<'_>) -> bool {
    headers.len()
        > usize::from(
            !request
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("user-agent")),
        )
}

fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

struct Hop {
    status: u16,
    headers: Vec<(String, String)>,
    content_length: Option<u64>,
    body: BodySource,
}

enum BodySource {
    #[cfg(any(test, feature = "test"))]
    Buffered(Vec<u8>),
    Http(ureq::Body),
}

fn send_hop(
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    request: &Request<'_>,
) -> Result<Hop, HttpError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(HttpError::UnsupportedUrl);
    }
    let address = request
        .resolve
        .map(|resolve| resolve(url).map_err(HttpError::Resolve))
        .transpose()?;
    #[cfg(any(test, feature = "test"))]
    if let Some(reply) = respond_for_test(url)? {
        return Ok(Hop {
            status: reply.status,
            headers: reply.headers,
            content_length: Some(reply.body.len() as u64),
            body: BodySource::Buffered(reply.body),
        });
    }
    let resolver = FixedResolver {
        host: url.host_str().map(str::to_owned),
        address,
        fallback: DefaultResolver::default(),
    };
    let config = ureq_config(request);
    let connector = ()
        .chain(ConnectProxyConnector::default())
        .chain(GuardedTcpConnector::new(
            request.cancel.clone(),
            request.stall_timeout,
        ))
        .chain(RustlsConnector::default());
    let agent = Agent::with_parts(config, connector, resolver);
    let mut builder = UreqRequest::builder().method(method).uri(url.as_str());
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let built = builder.body(body).map_err(|_| HttpError::InvalidHeader)?;
    let response = agent.run(built).map_err(|error| map_ureq(error, url))?;
    let (parts, body) = response.into_parts();
    let status = parts.status.as_u16();
    let response_headers: Vec<(String, String)> = parts
        .headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                value.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let content_length = body.content_length();
    Ok(Hop {
        status,
        headers: response_headers,
        content_length,
        body: BodySource::Http(body),
    })
}

fn ureq_config(request: &Request<'_>) -> Config {
    let proxy = match request.proxy {
        Proxy::System => ureq::Proxy::try_from_env(),
        Proxy::Refuse => None,
    };
    ureq::config::Config::builder()
        .http_status_as_error(false)
        .https_only(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(request.timeout))
        .timeout_connect(Some(request.connect_timeout))
        .timeout_recv_response(Some(request.timeout))
        .timeout_recv_body(Some(request.timeout))
        .max_response_header_size(MAX_HEAD)
        .user_agent(USER_AGENT)
        .proxy(proxy)
        .build()
}

fn stream_body(
    body: BodySource,
    url: &Url,
    limit: u64,
    cancel: Option<&AtomicBool>,
    sink: &mut impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(u64, String), HttpError> {
    let mut hasher = sha2::Sha256::new();
    let mut total = 0u64;
    let mut write = |chunk: &[u8]| -> Result<(), HttpError> {
        if cancelled(cancel) {
            return Err(HttpError::Cancelled);
        }
        total += chunk.len() as u64;
        if total > limit {
            return Err(HttpError::TooBig(limit));
        }
        hasher.update(chunk);
        sink(chunk).map_err(HttpError::Sink)
    };
    match body {
        #[cfg(any(test, feature = "test"))]
        BodySource::Buffered(bytes) => {
            for chunk in bytes.chunks(64 * 1024) {
                write(chunk)?;
            }
        }
        BodySource::Http(body) => {
            let mut reader = body.into_reader();
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                if cancelled(cancel) {
                    return Err(HttpError::Cancelled);
                }
                let read = reader
                    .read(&mut buffer)
                    .map_err(|error| map_ureq(ureq::Error::from(error), url))?;
                if read == 0 {
                    break;
                }
                write(&buffer[..read])?;
            }
        }
    }
    let digest: [u8; 32] = hasher.finalize().into();
    Ok((total, kg_domain::hex::encode(&digest)))
}

fn map_ureq(error: ureq::Error, url: &Url) -> HttpError {
    match error {
        ureq::Error::StatusCode(code) => HttpError::Status(code),
        ureq::Error::Timeout(_) => HttpError::Timeout,
        ureq::Error::HostNotFound => HttpError::Resolve(format!(
            "could not find {}",
            url.host_str().unwrap_or("the server")
        )),
        ureq::Error::Io(error) if error.kind() == io::ErrorKind::Interrupted => {
            HttpError::Cancelled
        }
        ureq::Error::Io(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            let host = url.host_str().unwrap_or("localhost");
            let port = url.port_or_known_default().unwrap_or(80);
            HttpError::NotListening(format!("{host}:{port}"))
        }
        ureq::Error::Io(error) => HttpError::Io(error),
        ureq::Error::BadUri(_) | ureq::Error::InvalidProxyUrl => HttpError::UnsupportedUrl,
        ureq::Error::Http(_) => HttpError::InvalidHeader,
        other => HttpError::Body(other.to_string()),
    }
}

struct FixedResolver {
    host: Option<String>,
    address: Option<SocketAddr>,
    fallback: DefaultResolver,
}

impl fmt::Debug for FixedResolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixedResolver")
            .field("host", &self.host)
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl UreqResolver for FixedResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if let (Some(host), Some(address)) = (&self.host, self.address)
            && uri
                .host()
                .is_some_and(|name| name.eq_ignore_ascii_case(host))
        {
            let port = uri
                .port_u16()
                .unwrap_or(if uri.scheme_str() == Some("https") {
                    443
                } else {
                    80
                });
            let mut addresses = self.empty();
            addresses.push(SocketAddr::new(address.ip(), port));
            return Ok(addresses);
        }
        self.fallback.resolve(uri, config, timeout)
    }
}

struct GuardedTcpConnector {
    cancel: Option<Arc<AtomicBool>>,
    stall: Option<Duration>,
}

impl GuardedTcpConnector {
    fn new(cancel: Option<Arc<AtomicBool>>, stall: Option<Duration>) -> Self {
        Self { cancel, stall }
    }
}

impl fmt::Debug for GuardedTcpConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuardedTcpConnector")
            .field("stall", &self.stall)
            .finish_non_exhaustive()
    }
}

impl<In: Transport> Connector<In> for GuardedTcpConnector {
    type Out = Either<In, GuardedTcpTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        if let Some(chained) = chained {
            return Ok(Some(Either::A(chained)));
        }
        if cancelled(self.cancel.as_deref()) {
            return Err(cancel_error());
        }
        let remaining = details
            .timeout
            .not_zero()
            .ok_or(ureq::Error::Timeout(details.timeout.reason))?;
        let wait = *remaining;
        let mut last = None;
        for address in &details.addrs {
            if cancelled(self.cancel.as_deref()) {
                return Err(cancel_error());
            }
            match TcpStream::connect_timeout(address, wait) {
                Ok(stream) => {
                    if details.config.no_delay() {
                        let _ = stream.set_nodelay(true);
                    }
                    return Ok(Some(Either::B(GuardedTcpTransport::new(
                        stream,
                        self.cancel.clone(),
                        self.stall,
                    ))));
                }
                Err(error) => last = Some(error),
            }
        }
        Err(last.map_or(ureq::Error::ConnectionFailed, ureq::Error::Io))
    }
}

struct GuardedTcpTransport {
    stream: TcpStream,
    buffers: LazyBuffers,
    cancel: Option<Arc<AtomicBool>>,
    stall: Option<Duration>,
    last_data: Instant,
    closed: bool,
}

impl GuardedTcpTransport {
    fn new(stream: TcpStream, cancel: Option<Arc<AtomicBool>>, stall: Option<Duration>) -> Self {
        Self {
            stream,
            buffers: LazyBuffers::new(8 * 1024, 8 * 1024),
            cancel,
            stall,
            last_data: Instant::now(),
            closed: false,
        }
    }

    fn wait_time(
        &self,
        deadline: Option<Instant>,
        timeout: NextTimeout,
    ) -> Result<Duration, ureq::Error> {
        if let Some(deadline) = deadline
            && Instant::now() >= deadline
        {
            return Err(ureq::Error::Timeout(timeout.reason));
        }
        if let Some(stall) = self.stall
            && self.last_data.elapsed() >= stall
        {
            return Err(ureq::Error::Timeout(timeout.reason));
        }
        let mut wait = deadline.map_or(Duration::from_secs(3600), |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        if let Some(stall) = self.stall {
            wait = wait.min(stall.saturating_sub(self.last_data.elapsed()));
        }
        if self.cancel.is_some() || self.stall.is_some() {
            wait = wait.min(POLL);
        }
        Ok(wait.max(Duration::from_millis(1)))
    }
}

impl fmt::Debug for GuardedTcpTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuardedTcpTransport")
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl Transport for GuardedTcpTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let deadline = timeout.not_zero().map(|wait| Instant::now() + *wait);
        let output = self.buffers.output()[..amount].to_vec();
        let mut offset = 0usize;
        while offset < output.len() {
            if cancelled(self.cancel.as_deref()) {
                return Err(cancel_error());
            }
            let wait = self.wait_time(deadline, timeout)?;
            self.stream
                .set_write_timeout(Some(wait))
                .map_err(ureq::Error::Io)?;
            match self.stream.write(&output[offset..]) {
                Ok(0) => {
                    self.closed = true;
                    return Err(ureq::Error::Io(io::Error::new(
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
                    if cancelled(self.cancel.as_deref()) {
                        return Err(cancel_error());
                    }
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                }
                Err(error) => return Err(ureq::Error::Io(error)),
            }
        }
        self.last_data = Instant::now();
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let deadline = timeout.not_zero().map(|wait| Instant::now() + *wait);
        loop {
            if cancelled(self.cancel.as_deref()) {
                return Err(cancel_error());
            }
            let wait = self.wait_time(deadline, timeout)?;
            self.stream
                .set_read_timeout(Some(wait))
                .map_err(ureq::Error::Io)?;
            let Self {
                stream,
                buffers,
                last_data,
                closed,
                ..
            } = self;
            let input = buffers.input_append_buf();
            match stream.read(input) {
                Ok(0) => {
                    buffers.input_appended(0);
                    *closed = true;
                    return Ok(false);
                }
                Ok(read) => {
                    buffers.input_appended(read);
                    *last_data = Instant::now();
                    return Ok(true);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    if let Some(stall) = self.stall
                        && self.last_data.elapsed() >= stall
                    {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                }
                Err(error) => return Err(ureq::Error::Io(error)),
            }
        }
    }

    fn is_open(&mut self) -> bool {
        !self.closed
    }
}

fn cancel_error() -> ureq::Error {
    ureq::Error::Io(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
}

#[cfg(any(test, feature = "test"))]
#[derive(Clone, Debug)]
pub struct TestReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[cfg(any(test, feature = "test"))]
type TestResponder = Rc<dyn Fn(&Url) -> Result<TestReply, HttpError>>;

#[cfg(any(test, feature = "test"))]
thread_local! {
    static TEST_RESPONDER: RefCell<Option<TestResponder>> = const { RefCell::new(None) };
}

#[cfg(any(test, feature = "test"))]
pub fn with_test_responder<R>(
    responder: impl Fn(&Url) -> Result<TestReply, HttpError> + 'static,
    body: impl FnOnce() -> R,
) -> R {
    struct Reset(Option<TestResponder>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_RESPONDER.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = TEST_RESPONDER.with(|slot| slot.borrow_mut().replace(Rc::new(responder)));
    let _reset = Reset(previous);
    body()
}

#[cfg(any(test, feature = "test"))]
fn respond_for_test(url: &Url) -> Result<Option<TestReply>, HttpError> {
    let responder = TEST_RESPONDER.with(|slot| slot.borrow().clone());
    match responder {
        Some(responder) => responder(url).map(Some),
        None => Ok(None),
    }
}

#[cfg(test)]
#[path = "http_test.rs"]
mod http_test;
