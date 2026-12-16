use std::collections::HashMap;
use std::io::BufReader;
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
        limit: 1024 * 1024,
        redirects: Redirects::None,
    }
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
    let mut options = request(&[("Authorization", "Bearer secret")]);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| loopback(url)),
    };
    let response = get(&server.url("/start"), &options).unwrap();
    assert_eq!(response.body, b"done");
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(header(&seen[0], "authorization"), Some("Bearer secret"));
    assert_eq!(header(&seen[1], "authorization"), Some("Bearer secret"));
}

#[test]
fn redirects_drop_authorization_when_the_origin_changes() {
    let target = Server::start(HashMap::from([("/final".to_owned(), Reply::ok("done"))]));
    let first = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect(target.url("/final").as_str()),
    )]));
    let mut options = request(&[("Authorization", "Bearer secret")]);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| loopback(url)),
    };
    let response = get(&first.url("/start"), &options).unwrap();
    assert_eq!(response.body, b"done");
    assert_eq!(
        header(&first.last(), "authorization"),
        Some("Bearer secret")
    );
    assert_eq!(header(&target.last(), "authorization"), None);
}

#[test]
fn redirects_refuse_a_disallowed_scheme() {
    let server = Server::start(HashMap::from([(
        "/start".to_owned(),
        Reply::redirect("file:///etc/passwd"),
    )]));
    let mut options = request(&[]);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| loopback(url)),
    };
    let error = get(&server.url("/start"), &options).err().unwrap();
    assert!(matches!(error, HttpError::Redirect(_)));
}

#[test]
fn redirects_stop_at_the_hop_limit() {
    let server = Server::start(HashMap::from([(
        "/loop".to_owned(),
        Reply::redirect("/loop"),
    )]));
    let mut options = request(&[]);
    options.redirects = Redirects::Follow {
        max: 2,
        allowed: Box::new(|url, _| loopback(url)),
    };
    let error = get(&server.url("/loop"), &options).err().unwrap();
    assert!(matches!(error, HttpError::Redirect(_)));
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

#[cfg(unix)]
#[test]
fn curl_size_exceeded_is_too_big_not_a_truncated_reply() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let args_file = dir.path().join("args.txt");
    let program = dir.path().join("fake-curl");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit 63\n",
        args_file.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let url = Url::parse("https://example.test/a?x=1").unwrap();
    let options = request(&[]);
    let error = super::curl::https_get_with(
        program.to_str().unwrap(),
        &url,
        "GET",
        &[],
        &[("User-Agent".to_owned(), USER_AGENT.to_owned())],
        &options,
        std::time::Instant::now() + Duration::from_secs(5),
    )
    .err()
    .unwrap();
    assert!(matches!(error, HttpError::TooBig));
    let args = std::fs::read_to_string(args_file).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args.first(), Some(&"--disable"));
    assert!(args.contains(&"--globoff"));
    assert!(!args.iter().any(|arg| arg.contains("example.test")));
}
