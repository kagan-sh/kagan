use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::Arc;

use super::*;
use crate::manifest::Method;
use crate::runtime::net::with_lookup;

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
    let error = with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
        || kg_core::http::with_test_curl(&program, || execute(&grants, &request, &cancel)),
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
    let grants = vec![Fetch {
        host: "api.example.test".into(),
        methods: BTreeSet::from([Method::Get]),
    }];
    let request = Request {
        url: Url::parse("https://api.example.test/x").unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let cancel = AtomicBool::new(false);
    let error = with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))]),
        || execute(&grants, &request, &cancel),
    )
    .unwrap_err();
    assert!(
        error.message().contains("169.254.169.254"),
        "{}",
        error.message()
    );
    assert_eq!(error.kind(), None);
}

#[cfg(unix)]
#[test]
fn a_redirect_to_a_granted_host_that_resolves_private_is_refused_without_contacting_it() {
    let dir = tempfile::tempdir().unwrap();
    let program = kg_core::http::fake_curl(
        dir.path(),
        r#"if [ "$url" = 'https://a.example.test/start' ]; then status='302 Found'; location='https://b.example.test/file'; reply_body=''; else reply_body='secret'; fi"#,
    )
    .unwrap();
    let grants = vec![
        Fetch {
            host: "a.example.test".into(),
            methods: BTreeSet::from([Method::Get]),
        },
        Fetch {
            host: "b.example.test".into(),
            methods: BTreeSet::from([Method::Get]),
        },
    ];
    let request = Request {
        url: Url::parse("https://a.example.test/start").unwrap(),
        method: "GET".into(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let cancel = AtomicBool::new(false);
    let error = with_lookup(
        |host, _| {
            let address = match host {
                "a.example.test" => Ipv4Addr::new(93, 184, 216, 34),
                _ => Ipv4Addr::new(169, 254, 169, 254),
            };
            Ok(vec![IpAddr::V4(address)])
        },
        || kg_core::http::with_test_curl(&program, || execute(&grants, &request, &cancel)),
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("urls.txt"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["https://a.example.test/start"]
    );
}
