use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use super::*;
use crate::manifest::Method;
use crate::runtime::net::with_lookup;
use kg_core::http::{HttpError, TestReply};

fn fetch_grant(host: &str) -> Fetch {
    Fetch {
        host: host.into(),
        methods: BTreeSet::from([Method::Get]),
    }
}

fn get(url: &str) -> Request {
    Request {
        url: Url::parse(url).unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn respond(
    lookup: impl Fn(&str, u16) -> std::io::Result<Vec<IpAddr>> + 'static,
    grants: &[Fetch],
    request: &Request,
    cancel: Arc<AtomicBool>,
    responder: impl Fn(&Url) -> Result<TestReply, HttpError> + 'static,
) -> Result<kg_script::Response, HostError> {
    with_lookup(lookup, || {
        kg_core::http::with_test_responder(responder, || execute(grants, request, cancel))
    })
}

#[test]
fn a_cancelled_fetch_does_not_start_a_request() {
    let cancel = Arc::new(AtomicBool::new(true));
    let request = get("http://127.0.0.1:9/x");
    let error = execute(&[], &request, cancel).unwrap_err();
    assert_eq!(error.message(), "fetch cancelled");
    assert_eq!(error.kind(), Some("cancelled"));
}

#[test]
fn a_cancelled_in_flight_fetch_returns_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (responded_tx, responded_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0u8; 1024];
        let _ = stream.read(&mut head);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n")
            .unwrap();
        stream.flush().unwrap();
        responded_tx.send(()).unwrap();
        let _ = release_rx.recv();
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let grants = vec![fetch_grant(&format!("http://127.0.0.1:{port}"))];
    let request = get(&format!("http://127.0.0.1:{port}/slow"));
    let worker = std::thread::spawn(move || execute(&grants, &request, worker_cancel).map(|_| ()));
    responded_rx
        .recv()
        .expect("the server sent the response head");
    cancel.store(true, Ordering::SeqCst);
    let error = worker.join().unwrap().unwrap_err();
    assert_eq!(error.message(), "fetch cancelled");
    assert_eq!(error.kind(), Some("cancelled"));
    release_tx.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn a_plugin_https_redirect_downgrade_to_a_granted_loopback_port_is_refused() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let port = target.local_addr().unwrap().port();
    let grants = vec![
        fetch_grant("api.example.test"),
        fetch_grant(&format!("http://127.0.0.1:{port}")),
    ];
    let request = get("https://api.example.test/start");
    let cancel = Arc::new(AtomicBool::new(false));
    let error = respond(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
        &grants,
        &request,
        cancel,
        move |_| {
            Ok(TestReply {
                status: 302,
                headers: vec![("Location".into(), format!("http://127.0.0.1:{port}/plain"))],
                body: Vec::new(),
            })
        },
    )
    .unwrap_err();
    assert_eq!(
        error.kind(),
        Some("redirect-refused"),
        "{}",
        error.message()
    );
    assert!(
        matches!(
            target.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ),
        "the downgrade target was contacted"
    );
}

#[test]
fn a_remote_fetch_that_resolves_to_a_private_address_is_refused() {
    let grants = vec![fetch_grant("api.example.test")];
    let request = get("https://api.example.test/x");
    let cancel = Arc::new(AtomicBool::new(false));
    let error = with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))]),
        || execute(&grants, &request, cancel),
    )
    .unwrap_err();
    assert!(
        error.message().contains("169.254.169.254"),
        "{}",
        error.message()
    );
    assert_eq!(error.kind(), None);
}

#[test]
fn a_redirect_to_a_granted_host_that_resolves_private_is_refused_without_contacting_it() {
    let grants = vec![fetch_grant("a.example.test"), fetch_grant("b.example.test")];
    let request = get("https://a.example.test/start");
    let cancel = Arc::new(AtomicBool::new(false));
    let visited = Arc::new(Mutex::new(Vec::new()));
    let seen = visited.clone();
    let error = respond(
        |host, _| {
            let address = match host {
                "a.example.test" => Ipv4Addr::new(93, 184, 216, 34),
                _ => Ipv4Addr::new(169, 254, 169, 254),
            };
            Ok(vec![IpAddr::V4(address)])
        },
        &grants,
        &request,
        cancel,
        move |url| {
            seen.lock().unwrap().push(url.to_string());
            Ok(TestReply {
                status: 302,
                headers: vec![("Location".into(), "https://b.example.test/file".into())],
                body: Vec::new(),
            })
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert_eq!(*visited.lock().unwrap(), ["https://a.example.test/start"]);
}

#[test]
fn a_test_responder_error_maps_to_its_kind() {
    let grants = vec![fetch_grant("api.example.test")];
    let request = get("https://api.example.test/x");
    let cancel = Arc::new(AtomicBool::new(false));
    let error = respond(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
        &grants,
        &request,
        cancel,
        |_| Err(HttpError::Body("miss".into())),
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("malformed"), "{error}");
}
