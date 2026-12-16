use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::manifest::Method;

#[test]
fn a_cancelled_fetch_does_not_start_a_request() {
    let cancel = AtomicBool::new(true);
    let request = Request {
        url: Url::parse("http://127.0.0.1:9/x").unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let error = execute(&[], &request, &cancel).unwrap_err();
    assert_eq!(error.message(), "fetch cancelled");
}

#[test]
fn a_cancelled_in_flight_fetch_returns_promptly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = [0u8; 1024];
        let _ = stream.read(&mut head);
        let _ = accepted_tx.send(());
        let _ =
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n");
        let _ = stream.flush();
        std::thread::sleep(Duration::from_millis(300));
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let grants = vec![Fetch {
        host: format!("http://127.0.0.1:{port}"),
        methods: BTreeSet::from([Method::Get]),
    }];
    let request = Request {
        url: Url::parse(&format!("http://127.0.0.1:{port}/slow")).unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let worker = std::thread::spawn(move || execute(&grants, &request, &worker_cancel).map(|_| ()));
    accepted_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("request reached the server");
    std::thread::sleep(Duration::from_millis(50));
    cancel.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let error = worker.join().unwrap().unwrap_err();
    assert_eq!(error.message(), "fetch cancelled");
    assert!(started.elapsed() < Duration::from_secs(2));
    server.join().unwrap();
}
