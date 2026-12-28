use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::runtime::net::with_lookup;
use kg_core::http::{HttpError, TestReply};

const PUBLIC: [u8; 4] = [93, 184, 216, 34];

#[test]
fn dest_stays_inside_the_data_folder() {
    for bad in ["..", "../x", "/abs", "a\\b", "a\0b", ""] {
        assert!(dest(bad).is_err(), "{bad:?}");
    }
    assert_eq!(dest("a/b.bin").unwrap(), PathBuf::from("a/b.bin"));
}

fn download_grants(hosts: &[(&str, u64)]) -> Vec<Download> {
    hosts
        .iter()
        .map(|(host, max_bytes)| Download {
            host: (*host).into(),
            max_bytes: *max_bytes,
        })
        .collect()
}

#[test]
fn max_bytes_over_the_hard_cap_is_refused_even_when_the_grant_is_lower() {
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let error = request_limit(&url, &grants, Some(HARD_MAX_DOWNLOAD_BYTES + 1)).unwrap_err();
    assert!(error.to_string().contains("hard cap"), "{error}");
    assert_eq!(request_limit(&url, &grants, Some(10)).unwrap(), 10);
}

#[test]
fn max_bytes_zero_is_refused_plainly() {
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let error = request_limit(&url, &grants, Some(0)).unwrap_err();
    let said = error.to_string();
    assert!(
        said.contains("maxBytes") && said.contains("at least 1"),
        "{said}"
    );
}

fn reply(status: u16, headers: Vec<(String, String)>, body: &[u8]) -> TestReply {
    TestReply {
        status,
        headers,
        body: body.to_vec(),
    }
}

struct Job<'a> {
    root: &'a crate::runtime::fs::roots::Root,
    grants: &'a [Download],
    url: &'a Url,
    relative: &'a str,
    expected: &'a str,
    limit: u64,
    cancel: Arc<AtomicBool>,
}

fn run_download<F, L>(lookup: L, job: Job<'_>, responder: F) -> Result<HostValue, HostError>
where
    F: Fn(&Url) -> Result<TestReply, HttpError> + 'static,
    L: Fn(&str, u16) -> std::io::Result<Vec<IpAddr>> + 'static,
{
    with_lookup(lookup, || {
        kg_core::http::with_test_responder(responder, || {
            execute(
                job.root,
                job.grants,
                job.url,
                Path::new(job.relative),
                digest(job.expected).unwrap(),
                job.limit,
                job.cancel,
            )
        })
    })
}

const ZERO_SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const PAYLOAD_SHA: &str = "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5";
const OVER_LIMIT_SHA: &str = "9f9f5111f7b27a781f1f1ddde5ebc2dd2b796bfc7365c9c28b548e564176929f";

fn run_public<F>(
    relative: &str,
    expected: &str,
    limit: u64,
    cancel: Arc<AtomicBool>,
    responder: F,
) -> (tempfile::TempDir, Result<HostValue, HostError>)
where
    F: Fn(&Url) -> Result<TestReply, HttpError> + 'static,
{
    let data = tempfile::tempdir().unwrap();
    let root = crate::runtime::fs::roots::hold(data.path()).unwrap();
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let result = run_download(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::from(PUBLIC))]),
        Job {
            root: &root,
            grants: &grants,
            url: &url,
            relative,
            expected,
            limit,
            cancel,
        },
        responder,
    );
    (data, result)
}

fn probe_download<L>(lookup: L, cancelled: bool) -> (String, Arc<AtomicBool>, Vec<String>)
where
    L: Fn(&str, u16) -> std::io::Result<Vec<IpAddr>> + 'static,
{
    let data = tempfile::tempdir().unwrap();
    let root = crate::runtime::fs::roots::hold(data.path()).unwrap();
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let cancel = Arc::new(AtomicBool::new(cancelled));
    let called = Arc::new(AtomicBool::new(false));
    let seen = called.clone();
    let error = run_download(
        lookup,
        Job {
            root: &root,
            grants: &grants,
            url: &url,
            relative: "tool.tgz",
            expected: PAYLOAD_SHA,
            limit: 1024,
            cancel,
        },
        move |_| {
            seen.store(true, Ordering::SeqCst);
            Ok(reply(200, Vec::new(), b"payload"))
        },
    )
    .unwrap_err()
    .to_string();
    let left = names(data.path());
    (error, called, left)
}

fn with_server<F>(
    grants: &[Download],
    url: &str,
    relative: &str,
    expected: &str,
    limit: u64,
    responder: F,
) -> Result<HostValue, HostError>
where
    F: Fn(&Url) -> Result<TestReply, HttpError> + 'static,
{
    let data = tempfile::tempdir().unwrap();
    let root = crate::runtime::fs::roots::hold(data.path()).unwrap();
    let url = Url::parse(url).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let result = run_download(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::from(PUBLIC))]),
        Job {
            root: &root,
            grants,
            url: &url,
            relative,
            expected,
            limit,
            cancel,
        },
        responder,
    );
    if result.is_ok() {
        let saved = data.path().join(relative);
        assert!(saved.is_file(), "the download was not saved");
        let _ = std::fs::remove_file(&saved);
    } else {
        assert_eq!(names(data.path()), Vec::<String>::new());
    }
    result
}

fn names(data: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![data.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                out.push(
                    path.strip_prefix(data)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_verified_download_lands_atomically_without_leaving_a_temp() {
    let expected = PAYLOAD_SHA;
    let (data, result) = run_public(
        "nested/tool.tgz",
        expected,
        1024,
        Arc::new(AtomicBool::new(false)),
        |_| Ok(reply(200, Vec::new(), b"payload")),
    );
    let outcome = result.unwrap();
    assert_eq!(
        crate::area::from_host(&outcome),
        serde_json::json!({
            "bytes": 7,
            "sha256": expected,
            "url": "https://cdn.example.test/tool.tgz",
        })
    );
    assert_eq!(
        std::fs::read(data.path().join("nested/tool.tgz")).unwrap(),
        b"payload"
    );
    assert_eq!(names(data.path()), ["nested/tool.tgz"]);
}

#[test]
fn download_passes_its_options_to_the_http_client() {
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let cancel = Arc::new(AtomicBool::new(false));
    let resolve = |url: &Url| net::check(url, net::Policy::Public);
    let request = request(&grants, 1024, cancel, &resolve);
    assert_eq!(request.method, "GET");
    assert!(request.headers.is_empty());
    assert!(request.body.is_empty());
    assert_eq!(request.timeout, Duration::from_secs(600));
    assert_eq!(request.connect_timeout, Duration::from_secs(30));
    assert_eq!(request.stall_timeout, Some(Duration::from_secs(60)));
    assert_eq!(request.limit, 1024);
    assert!(request.cancel.is_some());
    assert_eq!(request.proxy, kg_core::http::Proxy::Refuse);
}

#[test]
fn a_sha_mismatch_removes_the_temp_and_leaves_no_destination() {
    let (data, result) = run_public(
        "tool.tgz",
        ZERO_SHA,
        1024,
        Arc::new(AtomicBool::new(false)),
        |_| Ok(reply(200, Vec::new(), b"payload")),
    );
    let error = result.unwrap_err();
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[test]
fn an_over_limit_body_aborts_and_cleans_up() {
    let (data, result) = run_public(
        "tool.tgz",
        OVER_LIMIT_SHA,
        8,
        Arc::new(AtomicBool::new(false)),
        |_| Ok(reply(200, Vec::new(), b"0123456789abcdef")),
    );
    let error = result.unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(error.kind(), Some("too-big"));
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[test]
fn a_redirect_reauthorizes_and_lowers_the_byte_cap_to_the_next_grant() {
    let grants = download_grants(&[("a.example.test", 1024), ("b.example.test", 8)]);
    let visited = Arc::new(Mutex::new(Vec::new()));
    let seen = visited.clone();
    let error = with_server(
        &grants,
        "https://a.example.test/start",
        "tool.tgz",
        OVER_LIMIT_SHA,
        1024,
        move |url| {
            seen.lock().unwrap().push(url.to_string());
            if url.host_str() == Some("a.example.test") {
                Ok(reply(
                    302,
                    vec![("Location".into(), "https://b.example.test/file".into())],
                    b"",
                ))
            } else {
                Ok(reply(200, Vec::new(), b"0123456789abcdef"))
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(
        *visited.lock().unwrap(),
        [
            "https://a.example.test/start",
            "https://b.example.test/file",
        ]
    );
}

#[test]
fn a_redirect_to_an_ungranted_host_is_refused_without_contacting_it() {
    let grants = download_grants(&[("a.example.test", 1024)]);
    let visited = Arc::new(Mutex::new(Vec::new()));
    let seen = visited.clone();
    let error = with_server(
        &grants,
        "https://a.example.test/start",
        "tool.tgz",
        ZERO_SHA,
        1024,
        move |url| {
            seen.lock().unwrap().push(url.to_string());
            Ok(reply(
                302,
                vec![("Location".into(), "https://other.example.test/file".into())],
                b"",
            ))
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert_eq!(*visited.lock().unwrap(), ["https://a.example.test/start"]);
}

#[test]
fn a_non_success_status_leaves_no_destination_or_temp() {
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let error = with_server(
        &grants,
        "https://cdn.example.test/tool.tgz",
        "tool.tgz",
        ZERO_SHA,
        1024,
        |_| Ok(reply(404, Vec::new(), b"missing")),
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("status"), "{error}");
}

#[test]
fn a_cancelled_download_does_not_start_or_leave_a_file() {
    let (error, called, left) =
        probe_download(|_, _| Ok(vec![IpAddr::V4(Ipv4Addr::from(PUBLIC))]), true);
    assert!(error.contains("cancelled"), "{error}");
    assert!(!called.load(Ordering::SeqCst));
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn a_download_host_that_resolves_private_is_refused_before_contact() {
    let (error, called, left) = probe_download(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))]),
        false,
    );
    assert!(error.contains("169.254.169.254"), "{error}");
    assert!(!called.load(Ordering::SeqCst));
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn a_redirect_to_a_granted_host_that_resolves_private_is_refused_without_contacting_it() {
    let grants = download_grants(&[("a.example.test", 1024), ("b.example.test", 1024)]);
    let visited = Arc::new(Mutex::new(Vec::new()));
    let seen = visited.clone();
    let data = tempfile::tempdir().unwrap();
    let root = crate::runtime::fs::roots::hold(data.path()).unwrap();
    let url = Url::parse("https://a.example.test/start").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let error = run_download(
        move |host, _| {
            Ok(vec![IpAddr::V4(if host == "a.example.test" {
                Ipv4Addr::from(PUBLIC)
            } else {
                Ipv4Addr::new(169, 254, 169, 254)
            })])
        },
        Job {
            root: &root,
            grants: &grants,
            url: &url,
            relative: "tool.tgz",
            expected: ZERO_SHA,
            limit: 1024,
            cancel,
        },
        move |url| {
            seen.lock().unwrap().push(url.to_string());
            Ok(reply(
                302,
                vec![("Location".into(), "https://b.example.test/file".into())],
                b"",
            ))
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert_eq!(*visited.lock().unwrap(), ["https://a.example.test/start"]);
    assert_eq!(names(data.path()), Vec::<String>::new());
}
