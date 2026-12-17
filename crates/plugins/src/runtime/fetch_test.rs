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
    assert_eq!(error.kind(), Some("cancelled"));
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
    assert_eq!(error.kind(), Some("cancelled"));
    assert!(started.elapsed() < Duration::from_secs(2));
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn a_plugin_https_redirect_downgrade_to_a_granted_loopback_port_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;

    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let port = target.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("fake-curl");
    let script = format!(
        "#!/bin/sh
head_file=''
out_file=''
while [ $# -gt 0 ]; do
  case \"$1\" in
    --dump-header) head_file=\"$2\"; shift 2 ;;
    --output) out_file=\"$2\"; shift 2 ;;
    *) shift ;;
  esac
done
cat > /dev/null
{{
  printf 'HTTP/1.1 302 Found\\r\\n'
  printf 'Location: http://127.0.0.1:{port}/plain\\r\\n'
  printf 'Content-Length: 0\\r\\n\\r\\n'
}} > \"$head_file\"
: > \"$out_file\"
"
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let grants = vec![
        Fetch {
            host: "api.example.test".into(),
            methods: BTreeSet::from([Method::Get]),
        },
        Fetch {
            host: format!("http://127.0.0.1:{port}"),
            methods: BTreeSet::from([Method::Get]),
        },
    ];
    let request = Request {
        url: Url::parse("https://api.example.test/start").unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let cancel = AtomicBool::new(false);
    let error = kg_core::http::with_test_curl(&program, || execute(&grants, &request, &cancel))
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
