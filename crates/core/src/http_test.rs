use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use url::Url;

use super::*;

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    chunked: bool,
}

impl Reply {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            chunked: false,
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            chunked: false,
        }
    }

    fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    fn chunked(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self.chunked = true;
        self
    }

    fn redirect(to: &str) -> Self {
        Self::status(302).header("Location", to)
    }
}

#[derive(Clone)]
struct Seen {
    target: String,
    headers: Vec<(String, String)>,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start(routes: HashMap<String, Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
        };
        let seen = server.seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let target = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() <= 2 {
                        break;
                    }
                    let header = header.trim_end_matches(['\r', '\n']);
                    if let Some((name, value)) = header.split_once(':') {
                        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
                    }
                }
                let length = headers
                    .iter()
                    .find(|(name, _)| name == "content-length")
                    .and_then(|(_, value)| value.parse::<usize>().ok())
                    .unwrap_or(0);
                if length > 0 {
                    let mut body = vec![0u8; length];
                    reader.read_exact(&mut body).unwrap();
                }
                seen.lock().unwrap().push(Seen {
                    target: target.clone(),
                    headers,
                });
                let reply = routes
                    .get(&target)
                    .cloned()
                    .unwrap_or_else(|| Reply::status(404));
                let mut head = format!("HTTP/1.1 {} Test\r\nConnection: close\r\n", reply.status);
                for (name, value) in &reply.headers {
                    head.push_str(name);
                    head.push_str(": ");
                    head.push_str(value);
                    head.push_str("\r\n");
                }
                if reply.chunked {
                    head.push_str("Transfer-Encoding: chunked\r\n\r\n");
                    stream.write_all(head.as_bytes()).unwrap();
                    let split = reply.body.len().min(3);
                    for chunk in [&reply.body[..split], &reply.body[split..]] {
                        if chunk.is_empty() {
                            continue;
                        }
                        write!(stream, "{:x}\r\n", chunk.len()).unwrap();
                        stream.write_all(chunk).unwrap();
                        stream.write_all(b"\r\n").unwrap();
                    }
                    stream.write_all(b"0\r\n\r\n").unwrap();
                } else {
                    head.push_str("Content-Length: ");
                    head.push_str(&reply.body.len().to_string());
                    head.push_str("\r\n\r\n");
                    stream.write_all(head.as_bytes()).unwrap();
                    stream.write_all(&reply.body).unwrap();
                }
            }
        });
        server
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("{}{path}", self.url)).unwrap()
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn last(&self) -> Seen {
        self.seen().last().cloned().unwrap()
    }
}

fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
    seen.headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn loopback(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

fn request<'a>(headers: &'a [(&'a str, &'a str)]) -> Request<'a> {
    Request {
        headers,
        method: "GET",
        body: &[],
        timeout: Duration::from_secs(5),
        connect_timeout: Duration::from_secs(5),
        stall_timeout: None,
        limit: 1024 * 1024,
        redirects: Redirects::None,
        cancel: None,
        proxy: Proxy::Refuse,
        resolve: None,
    }
}

#[cfg(unix)]
fn https_get_fake(
    program: &std::path::Path,
    url: &Url,
    method: &str,
    body: &[u8],
    headers: &[(String, String)],
    options: &Request<'_>,
) -> Result<Response, HttpError> {
    with_test_curl(program, || {
        super::curl::https_get(
            url,
            method,
            body,
            headers,
            options,
            std::time::Instant::now() + Duration::from_secs(5),
            None,
        )
    })
}

fn following<'a>(headers: &'a [(&'a str, &'a str)]) -> Request<'a> {
    let mut options = request(headers);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| loopback(url)),
    };
    options
}

#[test]
fn loopback_get_reads_a_content_length_body() {
    let server = Server::start(HashMap::from([(
        "/hello".to_owned(),
        Reply::ok("hello world"),
    )]));
    let response = get(&server.url("/hello"), &request(&[("X-Test", "value")])).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"hello world");
    assert_eq!(response.content_length, Some(11));
    let seen = server.last();
    assert_eq!(seen.target, "/hello");
    assert_eq!(header(&seen, "user-agent"), Some(USER_AGENT));
    assert_eq!(header(&seen, "x-test"), Some("value"));
}

#[test]
fn loopback_get_reads_a_chunked_body() {
    let server = Server::start(HashMap::from([(
        "/chunked".to_owned(),
        Reply::status(200).chunked("Wikipedia"),
    )]));
    let response = get(&server.url("/chunked"), &request(&[])).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"Wikipedia");
    assert_eq!(response.content_length, None);
}

#[test]
fn redirects_follow_relative_locations_and_keep_authorization_same_origin() {
    let server = Server::start(HashMap::from([
        ("/start".to_owned(), Reply::redirect("/final")),
        ("/final".to_owned(), Reply::ok("done")),
    ]));
    let options = following(&[("Authorization", "Bearer secret")]);
    let response = get(&server.url("/start"), &options).unwrap();
    assert_eq!(response.body, b"done");
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(header(&seen[0], "authorization"), Some("Bearer secret"));
    assert_eq!(header(&seen[1], "authorization"), Some("Bearer secret"));
}

#[test]
fn redirects_refuse_cross_origin_authorization() {
    let target = Server::start(HashMap::from([("/final".to_owned(), Reply::ok("done"))]));
    let first = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect(target.url("/final").as_str()),
    )]));
    let options = following(&[("Authorization", "Bearer secret")]);
    let error = get(&first.url("/start"), &options).err().unwrap();
    assert!(
        matches!(
            error,
            HttpError::Redirect(RedirectRefused::Authorization { .. })
        ),
        "{error}"
    );
    assert!(
        target.seen().is_empty(),
        "the cross-origin target was contacted"
    );
}

#[test]
fn redirects_refuse_cross_origin_caller_headers() {
    let target = Server::start(HashMap::from([("/final".to_owned(), Reply::ok("done"))]));
    let first = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect(target.url("/final").as_str()),
    )]));
    let options = following(&[("X-Api-Key", "secret")]);
    let error = get(&first.url("/start"), &options).err().unwrap();
    assert!(
        matches!(error, HttpError::Redirect(RedirectRefused::Headers { .. })),
        "{error}"
    );
    assert!(
        target.seen().is_empty(),
        "the cross-origin target was contacted"
    );
}

#[test]
fn redirects_refuse_cross_origin_for_non_get() {
    let target = Server::start(HashMap::from([("/final".to_owned(), Reply::ok("done"))]));
    let first = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::status(308).header("Location", target.url("/final").as_str()),
    )]));
    let mut options = following(&[]);
    options.method = "POST";
    options.body = b"payload";
    let error = get(&first.url("/start"), &options).err().unwrap();
    assert!(
        matches!(
            error,
            HttpError::Redirect(RedirectRefused::CrossOriginWrite { .. })
        ),
        "{error}"
    );
    assert!(
        target.seen().is_empty(),
        "the POST was replayed cross-origin"
    );
}

#[cfg(unix)]
#[test]
fn redirects_refuse_an_https_downgrade_to_a_granted_loopback_port() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let port = target.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(
        dir.path(),
        &format!("status='302 Found'\nlocation='http://127.0.0.1:{port}/plain'\n"),
    )
    .unwrap();
    let url = Url::parse("https://api.example.test/start").unwrap();
    let mut options = request(&[]);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| {
            url.host_str() == Some("api.example.test") || url.host_str() == Some("127.0.0.1")
        }),
    };
    let error = with_test_curl(&program, || get(&url, &options))
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            HttpError::Redirect(RedirectRefused::Downgrade { .. })
        ),
        "{error}"
    );
    assert!(
        matches!(target.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the downgrade target was contacted"
    );
}

#[test]
fn a_cancelled_in_flight_request_body_write_returns_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, wait) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let _ = wait.recv_timeout(Duration::from_secs(5));
        drop(stream);
    });
    let cancel = AtomicBool::new(false);
    let body = vec![b'x'; 32 * 1024 * 1024];
    let url = Url::parse(&format!("http://127.0.0.1:{port}/upload")).unwrap();
    let started = std::time::Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let mut options = request(&[]);
        options.method = "POST";
        options.body = &body;
        options.cancel = Some(&cancel);
        let error = get(&url, &options).err().expect("a cancelled request");
        assert!(matches!(error, HttpError::Cancelled), "{error}");
        assert!(started.elapsed() < Duration::from_secs(2));
    });
    let _ = done.send(());
    server.join().unwrap();
}

#[test]
fn redirects_refuse_a_disallowed_scheme() {
    let server = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect("file:///etc/passwd"),
    )]));
    let options = following(&[]);
    let error = get(&server.url("/start"), &options).err().unwrap();
    assert!(matches!(
        error,
        HttpError::Redirect(RedirectRefused::NotAllowed)
    ));
}

#[test]
fn redirects_stop_at_the_hop_limit() {
    let server = Server::start(HashMap::from([(
        "/loop".to_owned(),
        Reply::redirect("/loop"),
    )]));
    let options = following(&[]);
    let error = get(&server.url("/loop"), &options).err().unwrap();
    assert!(matches!(
        error,
        HttpError::Redirect(RedirectRefused::TooMany)
    ));
    assert_eq!(server.seen().len(), 3);
}

#[test]
fn headers_with_control_characters_are_refused() {
    let server = Server::start(HashMap::new());
    for (name, value) in [
        ("X-Test", "bad\r\nInjected: yes"),
        ("Bad\r\nName", "ok"),
        ("X-Test", "bad\n"),
        ("X-Test", "bad\0"),
    ] {
        let error = get(&server.url("/"), &request(&[(name, value)]))
            .err()
            .unwrap();
        assert!(
            matches!(error, HttpError::InvalidHeader),
            "{name:?}: {value:?}"
        );
    }
    assert!(server.seen().is_empty());
}

#[test]
fn curl_config_quotes_values_and_refuses_control_characters() {
    use super::curl::{config_quote, curl_config};

    let url = Url::parse("https://example.test/a?b=c").unwrap();
    let headers = vec![
        ("Authorization".to_owned(), "Bearer a\"b\\c".to_owned()),
        ("X-Test".to_owned(), "plain".to_owned()),
    ];
    let config = curl_config(&url, &headers).unwrap();
    assert_eq!(
        config,
        "url = \"https://example.test/a?b=c\"\nheader = \"Authorization: Bearer a\\\"b\\\\c\"\nheader = \"X-Test: plain\"\n"
    );
    assert_eq!(config_quote("a\"b\\c").unwrap(), "\"a\\\"b\\\\c\"");
    for bad in ["bad\r\nvalue", "bad\nvalue", "bad\rvalue", "bad\0value"] {
        assert!(config_quote(bad).is_none(), "{bad:?} must be refused");
    }
    let bad_header = [("X-Test".to_owned(), "bad\r\nX: y".to_owned())];
    assert!(curl_config(&url, &bad_header).is_err());
}

#[test]
fn cancelling_a_loopback_request_closes_the_socket_promptly() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    let (closed_tx, closed_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = [0u8; 1024];
        let _ = stream.read(&mut head);
        let _ = accepted_tx.send(());
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let _ =
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        let mut byte = [0u8; 1];
        let closed = matches!(stream.read(&mut byte), Ok(0));
        let _ = closed_tx.send(closed);
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let url = Url::parse(&format!("http://127.0.0.1:{port}/slow")).unwrap();
    let worker = std::thread::spawn(move || {
        let mut options = request(&[]);
        options.cancel = Some(&worker_cancel);
        get(&url, &options).map(|_| ())
    });
    accepted_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("request reached the server");
    std::thread::sleep(Duration::from_millis(50));
    cancel.store(true, Ordering::SeqCst);
    let resumed = std::time::Instant::now();
    let error = worker.join().unwrap().unwrap_err();
    assert!(matches!(error, HttpError::Cancelled), "{error}");
    assert!(resumed.elapsed() < Duration::from_secs(2));
    assert!(closed_rx.recv_timeout(Duration::from_secs(2)).unwrap());
    server.join().unwrap();
}

#[test]
fn methods_other_than_get_and_post_are_refused_before_connecting() {
    for method in ["HEAD", "PUT", "DELETE", "PATCH"] {
        let mut options = request(&[]);
        options.method = method;
        let url = Url::parse("http://127.0.0.1:9/x").unwrap();
        let error = get(&url, &options).err().unwrap();
        assert!(
            matches!(error, HttpError::InvalidMethod),
            "{method}: {error}"
        );
    }
}

#[test]
fn a_loopback_reply_over_the_limit_is_too_big() {
    let server = Server::start(HashMap::from([("/big".to_owned(), Reply::ok("12345"))]));
    let mut options = request(&[]);
    options.limit = 4;
    let error = get(&server.url("/big"), &options).err().unwrap();
    assert!(matches!(error, HttpError::TooBig(4)), "{error}");
    assert_eq!(server.seen().len(), 1);
}

#[test]
fn a_refused_loopback_connection_says_nothing_is_listening() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let url = Url::parse(&format!("http://127.0.0.1:{port}/x")).unwrap();
    let error = get(&url, &request(&[])).err().unwrap();
    assert_eq!(
        error.to_string(),
        format!("nothing is listening on 127.0.0.1:{port}")
    );
}

#[test]
fn download_checks_http_status_before_writing_to_the_sink() {
    let mut reply = Reply::ok("missing");
    reply.status = 404;
    let server = Server::start(HashMap::from([("/gone".to_owned(), reply)]));
    let url = server.url("/gone");
    let options = request(&[]);
    let mut written = Vec::new();
    let error = download(&url, &options, None, |chunk| {
        written.extend_from_slice(chunk);
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(error, HttpError::Status(404)), "{error}");
    assert!(written.is_empty(), "the error body reached the disk sink");
}

#[test]
fn download_stall_timeout_fires_before_the_total_deadline() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0u8; 1024];
        let _ = stream.read(&mut head);
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nx");
        let _ = stream.flush();
        std::thread::sleep(Duration::from_secs(1));
    });
    let url = Url::parse(&format!("http://127.0.0.1:{port}/slow")).unwrap();
    let mut options = request(&[]);
    options.timeout = Duration::from_secs(5);
    options.stall_timeout = Some(Duration::from_millis(80));
    let mut written = Vec::new();
    let started = std::time::Instant::now();
    let error = download(&url, &options, None, |chunk| {
        written.extend_from_slice(chunk);
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(error, HttpError::Timeout), "{error}");
    assert!(started.elapsed() < options.timeout);
    assert!(written.is_empty());
    server.join().unwrap();
}

#[cfg(unix)]
fn flag_value<'a>(args: &'a [&'a str], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1])
}

#[cfg(unix)]
#[test]
fn curl_size_exceeded_is_too_big_not_a_truncated_reply() {
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(dir.path(), "exit_code=63").unwrap();
    let url = Url::parse("https://example.test/a?x=1").unwrap();
    let options = request(&[]);
    let headers = [("User-Agent".to_owned(), USER_AGENT.to_owned())];
    let error = https_get_fake(&program, &url, "GET", &[], &headers, &options)
        .err()
        .unwrap();
    assert!(matches!(error, HttpError::TooBig(_)));
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args.first(), Some(&"--disable"));
    assert!(args.contains(&"--globoff"));
    assert!(!args.iter().any(|arg| arg.contains("example.test")));
    assert_eq!(flag_value(&args, "--max-filesize"), Some("1048577"));
}

#[cfg(unix)]
#[test]
fn curl_transport_keeps_its_proxy_protocol_redirect_and_upload_guards() {
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(dir.path(), "reply_body='ok'").unwrap();
    let url = Url::parse("https://example.test/upload?x=1").unwrap();
    let mut options = request(&[]);
    options.stall_timeout = Some(Duration::from_secs(60));
    let headers = vec![
        ("User-Agent".to_owned(), USER_AGENT.to_owned()),
        ("X-Test".to_owned(), "value".to_owned()),
    ];
    let response = https_get_fake(&program, &url, "POST", b"payload", &headers, &options).unwrap();
    assert_eq!(response.body, b"ok");
    let text = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let args: Vec<&str> = text.lines().collect();
    assert_eq!(flag_value(&args, "--noproxy"), Some("*"), "{args:?}");
    assert_eq!(flag_value(&args, "--proto"), Some("=https"), "{args:?}");
    assert_eq!(
        flag_value(&args, "--proto-redir"),
        Some("=https"),
        "{args:?}"
    );
    assert_eq!(flag_value(&args, "--max-redirs"), Some("0"), "{args:?}");
    assert_eq!(flag_value(&args, "--request"), Some("POST"), "{args:?}");
    assert_eq!(flag_value(&args, "--speed-limit"), Some("1"), "{args:?}");
    assert_eq!(flag_value(&args, "--speed-time"), Some("60"), "{args:?}");
    let max_time: f64 = flag_value(&args, "--max-time")
        .expect("max-time")
        .parse()
        .unwrap();
    assert!((4.9..=5.0).contains(&max_time), "{args:?}");
    let upload = flag_value(&args, "--data-binary").expect("upload flag");
    assert!(upload.starts_with('@'), "{upload}");
    assert_eq!(
        std::fs::read(dir.path().join("upload.bin")).unwrap(),
        b"payload"
    );
    let config = std::fs::read_to_string(dir.path().join("config.txt")).unwrap();
    assert!(config.contains("url = \"https://example.test/upload?x=1\""));
    assert!(config.contains("header = \"X-Test: value\""));
    assert!(config.contains("header = \"User-Agent: kagan/"));
}

#[cfg(unix)]
#[test]
fn curl_connects_to_the_vetted_address_with_a_bracketed_ipv6_literal() {
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(dir.path(), "reply_body='ok'").unwrap();
    let url = Url::parse("https://example.test/a").unwrap();
    let mut options = request(&[]);
    let address = std::net::SocketAddr::new(
        std::net::IpAddr::V6("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()),
        443,
    );
    let resolve = move |_: &Url| Ok(address);
    options.resolve = Some(&resolve);
    let response = with_test_curl(&program, || get(&url, &options)).unwrap();
    assert_eq!(response.body, b"ok");
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(
        flag_value(&args, "--resolve"),
        Some("example.test:443:[2606:2800:220:1:248:1893:25c8:1946]"),
        "{args:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_system_proxy_request_leaves_curl_proxy_environment_alone() {
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(dir.path(), "reply_body='ok'").unwrap();
    let url = Url::parse("https://example.test/plain").unwrap();
    let mut options = request(&[]);
    options.proxy = Proxy::System;
    let headers = [("User-Agent".to_owned(), USER_AGENT.to_owned())];
    let response = https_get_fake(&program, &url, "GET", &[], &headers, &options).unwrap();
    assert_eq!(response.body, b"ok");
    let text = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let args: Vec<&str> = text.lines().collect();
    assert_eq!(flag_value(&args, "--noproxy"), None, "{args:?}");
}

#[test]
fn a_missing_curl_says_how_to_install_it() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("no-such-curl");
    let url = Url::parse("https://example.test/plain").unwrap();
    let options = request(&[]);
    let error = with_test_curl(&program, || get(&url, &options))
        .err()
        .unwrap();
    assert!(matches!(error, HttpError::MissingCurl), "{error}");
    assert_eq!(
        error.to_string(),
        "kagan needs curl to reach HTTPS; install curl"
    );
}

#[cfg(unix)]
#[test]
fn curl_exit_codes_become_plain_sentences() {
    let cases = [
        (6, "could not find example.test", false),
        (7, "could not connect to example.test", false),
        (28, "the request timed out", true),
        (
            35,
            "could not establish a secure connection to example.test",
            false,
        ),
        (60, "the certificate for example.test did not verify", false),
    ];
    for (code, sentence, timeout) in cases {
        let dir = tempfile::tempdir().unwrap();
        let program = fake_curl(dir.path(), &format!("exit_code={code}")).unwrap();
        let url = Url::parse("https://example.test/a").unwrap();
        let options = request(&[]);
        let error = with_test_curl(&program, || get(&url, &options))
            .err()
            .unwrap();
        if timeout {
            assert!(matches!(error, HttpError::Timeout), "exit {code}: {error}");
        }
        assert_eq!(error.to_string(), sentence, "exit {code}");
    }
}

#[cfg(unix)]
#[test]
fn curl_stderr_is_not_prefixed_twice() {
    let dir = tempfile::tempdir().unwrap();
    let program = fake_curl(
        dir.path(),
        "echo 'curl: (1) unsupported protocol' >&2\nexit_code=1",
    )
    .unwrap();
    let url = Url::parse("https://example.test/a").unwrap();
    let options = request(&[]);
    let error = with_test_curl(&program, || get(&url, &options))
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "curl: (1) unsupported protocol");
}
