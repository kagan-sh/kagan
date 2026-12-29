use std::collections::HashMap;
use std::io::{BufRead as _, BufReader};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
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
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let target = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) <= 2 {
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
                    let _ = reader.read_exact(&mut body);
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
                    let _ = stream.write_all(head.as_bytes());
                    let split = reply.body.len().min(3);
                    for chunk in [&reply.body[..split], &reply.body[split..]] {
                        if chunk.is_empty() {
                            continue;
                        }
                        let _ = write!(stream, "{:x}\r\n", chunk.len());
                        let _ = stream.write_all(chunk);
                        let _ = stream.write_all(b"\r\n");
                    }
                    let _ = stream.write_all(b"0\r\n\r\n");
                } else {
                    head.push_str("Content-Length: ");
                    head.push_str(&reply.body.len().to_string());
                    head.push_str("\r\n\r\n");
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&reply.body);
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

#[test]
fn redirects_refuse_an_https_downgrade() {
    let from = Url::parse("https://api.example.test/start").unwrap();
    let to = Url::parse("http://127.0.0.1:9/plain").unwrap();
    let error = check_redirect(&from, &to, "GET", false, false).unwrap_err();
    assert!(
        matches!(
            error,
            HttpError::Redirect(RedirectRefused::Downgrade { .. })
        ),
        "{error}"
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
    let cancel = Arc::new(AtomicBool::new(false));
    let body = vec![b'x'; 32 * 1024 * 1024];
    let url = Url::parse(&format!("http://127.0.0.1:{port}/upload")).unwrap();
    let started = std::time::Instant::now();
    std::thread::scope(|scope| {
        let trigger = cancel.clone();
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            trigger.store(true, Ordering::SeqCst);
        });
        let mut options = request(&[]);
        options.method = "POST";
        options.body = &body;
        options.cancel = Some(cancel);
        let error = get(&url, &options).expect_err("a cancelled request");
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
fn cancelling_a_loopback_request_closes_the_socket_promptly() {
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
        options.cancel = Some(worker_cancel);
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
fn download_streams_chunks_and_digests() {
    let server = Server::start(HashMap::from([("/file".to_owned(), Reply::ok("payload"))]));
    let options = request(&[]);
    let mut written = Vec::new();
    let outcome = download(&server.url("/file"), &options, None, |chunk| {
        written.extend_from_slice(chunk);
        Ok(())
    })
    .unwrap();
    assert_eq!(written, b"payload");
    assert_eq!(outcome.bytes, 7);
    assert_eq!(
        outcome.sha256,
        "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5"
    );
}

fn redirect_to_final() -> (Server, Server) {
    let target = Server::start(HashMap::from([("/final".to_owned(), Reply::ok("done"))]));
    let first = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect(target.url("/final").as_str()),
    )]));
    (first, target)
}

#[test]
fn download_refuses_cross_origin_authorization_redirects() {
    let (first, target) = redirect_to_final();
    let options = following(&[("Authorization", "Bearer secret")]);
    let error = download(&first.url("/start"), &options, None, |_| Ok(()))
        .err()
        .unwrap();
    assert!(
        matches!(
            error,
            HttpError::Redirect(RedirectRefused::Authorization { .. })
        ),
        "{error}"
    );
    assert!(target.seen().is_empty());
}

#[test]
fn download_refuses_cross_origin_caller_header_redirects() {
    let (first, target) = redirect_to_final();
    let options = following(&[("X-Api-Key", "secret")]);
    let error = download(&first.url("/start"), &options, None, |_| Ok(()))
        .err()
        .unwrap();
    assert!(
        matches!(error, HttpError::Redirect(RedirectRefused::Headers { .. })),
        "{error}"
    );
    assert!(target.seen().is_empty());
}

#[test]
fn download_stall_timeout_fires_before_the_total_deadline() {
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
    assert!(written.len() <= 1);
    server.join().unwrap();
}

#[test]
fn a_custom_resolver_connects_to_the_vetted_address() {
    let server = Server::start(HashMap::from([("/vetted".to_owned(), Reply::ok("ok"))]));
    let port = Url::parse(&server.url).unwrap().port().unwrap();
    let url = Url::parse(&format!("http://example.test:{port}/vetted")).unwrap();
    let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let resolve = move |_: &Url| Ok(address);
    let mut options = request(&[]);
    options.resolve = Some(&resolve);
    let response = get(&url, &options).unwrap();
    assert_eq!(response.body, b"ok");
    assert_eq!(server.last().target, "/vetted");
}

#[test]
fn a_system_proxy_request_uses_the_proxy_environment_and_refuse_ignores_it() {
    if std::env::var_os("KAGAN_PROXY_ENV_TEST").is_none() {
        crate::tests::run_self(
            "http::http_test::a_system_proxy_request_uses_the_proxy_environment_and_refuse_ignores_it",
            &[
                ("KAGAN_PROXY_ENV_TEST", "1"),
                ("HTTP_PROXY", "http://127.0.0.1:9"),
                ("http_proxy", "http://127.0.0.1:9"),
                ("HTTPS_PROXY", "http://127.0.0.1:9"),
                ("https_proxy", "http://127.0.0.1:9"),
                ("ALL_PROXY", "http://127.0.0.1:9"),
                ("all_proxy", "http://127.0.0.1:9"),
            ],
            &["NO_PROXY", "no_proxy"],
        );
        return;
    }
    let mut options = request(&[]);
    options.proxy = Proxy::System;
    assert!(ureq_config(&options).proxy().is_some());
    options.proxy = Proxy::Refuse;
    assert!(ureq_config(&options).proxy().is_none());
}

#[test]
fn test_responder_answers_without_network() {
    let reply = TestReply {
        status: 302,
        headers: vec![("Location".into(), "https://example.test/final".into())],
        body: Vec::new(),
    };
    let url = Url::parse("https://example.test/start").unwrap();
    let mut options = request(&[]);
    options.redirects = Redirects::Follow {
        max: 1,
        allowed: Box::new(|_, _| true),
    };
    let response = with_test_responder(
        move |url| {
            if url.path() == "/start" {
                Ok(reply.clone())
            } else {
                Ok(TestReply {
                    status: 200,
                    headers: Vec::new(),
                    body: b"done".to_vec(),
                })
            }
        },
        || get(&url, &options).unwrap(),
    );
    assert_eq!(response.body, b"done");
    assert_eq!(response.url, "https://example.test/final");
}
