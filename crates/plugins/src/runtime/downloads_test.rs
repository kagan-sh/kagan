#[cfg(unix)]
use std::net::{IpAddr, Ipv4Addr};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::*;
#[cfg(unix)]
use crate::runtime::net::with_lookup;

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

#[cfg(unix)]
struct Case<'a> {
    data: &'a Path,
    program: &'a Path,
    grants: &'a [Download],
    url: &'a str,
    relative: &'a str,
    expected: &'a str,
    limit: u64,
}

#[cfg(unix)]
struct Fixture {
    root: tempfile::TempDir,
    data: tempfile::TempDir,
    program: PathBuf,
    grants: Vec<Download>,
}

#[cfg(unix)]
impl Fixture {
    fn new(script: &str, hosts: &[(&str, u64)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let program = kg_core::http::fake_curl(root.path(), script).unwrap();
        let data = tempfile::tempdir().unwrap();
        Self {
            root,
            data,
            program,
            grants: download_grants(hosts),
        }
    }

    fn run(
        &self,
        url: &str,
        relative: &str,
        expected: &str,
        limit: u64,
    ) -> Result<HostValue, HostError> {
        let cancel = Arc::new(AtomicBool::new(false));
        download(
            &Case {
                data: self.data.path(),
                program: &self.program,
                grants: &self.grants,
                url,
                relative,
                expected,
                limit,
            },
            &cancel,
        )
    }
}

#[cfg(unix)]
fn download(case: &Case<'_>, cancel: &Arc<AtomicBool>) -> Result<HostValue, HostError> {
    let root = crate::runtime::fs::roots::hold(case.data).unwrap();
    let url = Url::parse(case.url).unwrap();
    with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
        || {
            kg_core::http::with_test_curl(case.program, || {
                execute(
                    &root,
                    case.grants,
                    &url,
                    Path::new(case.relative),
                    digest(case.expected).unwrap(),
                    case.limit,
                    cancel,
                )
            })
        },
    )
}

#[cfg(unix)]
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
                        .into_owned(),
                );
            }
        }
    }
    out.sort();
    out
}

#[cfg(unix)]
#[test]
fn a_verified_download_lands_atomically_without_leaving_a_temp() {
    let fixture = Fixture::new("reply_body='payload'", &[("cdn.example.test", 1024)]);
    let expected = "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5";
    let outcome = fixture
        .run(
            "https://cdn.example.test/tool.tgz",
            "nested/tool.tgz",
            expected,
            1024,
        )
        .unwrap();
    assert_eq!(
        crate::area::from_host(&outcome),
        serde_json::json!({
            "bytes": 7,
            "sha256": expected,
            "url": "https://cdn.example.test/tool.tgz",
        })
    );
    assert_eq!(
        std::fs::read(fixture.data.path().join("nested/tool.tgz")).unwrap(),
        b"payload"
    );
    assert_eq!(names(fixture.data.path()), ["nested/tool.tgz"]);
}

#[cfg(unix)]
#[test]
fn download_passes_its_options_to_the_http_client() {
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let cancel = AtomicBool::new(false);
    let resolve = |url: &Url| net::check(url, net::Policy::Public);
    let request = request(&grants, 1024, &cancel, &resolve);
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

#[cfg(unix)]
#[test]
fn a_sha_mismatch_removes_the_temp_and_leaves_no_destination() {
    let fixture = Fixture::new("reply_body='payload'", &[("cdn.example.test", 1024)]);
    let error = fixture
        .run(
            "https://cdn.example.test/tool.tgz",
            "tool.tgz",
            "0000000000000000000000000000000000000000000000000000000000000000",
            1024,
        )
        .unwrap_err();
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn an_over_limit_body_aborts_and_cleans_up() {
    let fixture = Fixture::new(
        "omit_length=1\nreply_body='0123456789abcdef'",
        &[("cdn.example.test", 1024)],
    );
    let error = fixture
        .run(
            "https://cdn.example.test/tool.tgz",
            "tool.tgz",
            "9f9f5111f7b27a781f1f1ddde5ebc2dd2b796bfc7365c9c28b548e564176929f",
            8,
        )
        .unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(error.kind(), Some("too-big"));
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_redirect_reauthorizes_and_lowers_the_byte_cap_to_the_next_grant() {
    let script = r#"case "$url" in
  https://a.example.test/start) status='302 Found'; location='https://b.example.test/file'; reply_body='' ;;
  https://b.example.test/file) reply_body='0123456789abcdef' ;;
esac"#;
    let fixture = Fixture::new(script, &[("a.example.test", 1024), ("b.example.test", 8)]);
    let error = fixture
        .run(
            "https://a.example.test/start",
            "tool.tgz",
            "9f9f5111f7b27a781f1f1ddde5ebc2dd2b796bfc7365c9c28b548e564176929f",
            1024,
        )
        .unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
    let urls = std::fs::read_to_string(fixture.root.path().join("urls.txt")).unwrap();
    assert_eq!(
        urls.lines().collect::<Vec<_>>(),
        [
            "https://a.example.test/start",
            "https://b.example.test/file",
        ]
    );
}

#[cfg(unix)]
fn assert_redirect_refused(fixture: &Fixture, error: &HostError) {
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert_eq!(
        std::fs::read_to_string(fixture.root.path().join("urls.txt"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["https://a.example.test/start"]
    );
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_redirect_to_an_ungranted_host_is_refused_without_contacting_it() {
    let script = r#"if [ "$url" = 'https://a.example.test/start' ]; then status='302 Found'; location='https://other.example.test/file'; reply_body=''; fi"#;
    let fixture = Fixture::new(script, &[("a.example.test", 1024)]);
    let error = fixture
        .run(
            "https://a.example.test/start",
            "tool.tgz",
            "0000000000000000000000000000000000000000000000000000000000000000",
            1024,
        )
        .unwrap_err();
    assert_redirect_refused(&fixture, &error);
}

#[cfg(unix)]
#[test]
fn a_non_success_status_leaves_no_destination_or_temp() {
    let fixture = Fixture::new(
        "status='404 Not Found'; reply_body='missing'",
        &[("cdn.example.test", 1024)],
    );
    let error = fixture
        .run(
            "https://cdn.example.test/tool.tgz",
            "tool.tgz",
            "0000000000000000000000000000000000000000000000000000000000000000",
            1024,
        )
        .unwrap_err();
    assert_eq!(error.kind(), Some("status"), "{error}");
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn cancelling_an_in_flight_download_kills_curl_and_cleans_up() {
    let fixture = tempfile::tempdir().unwrap();
    let program = kg_core::http::fake_curl(fixture.path(), "exec sleep 30").unwrap();
    let data = tempfile::tempdir().unwrap();
    let data_path = data.path().to_path_buf();
    let grants = download_grants(&[("cdn.example.test", 1024)]);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker = std::thread::spawn(move || {
        let url = "https://cdn.example.test/tool.tgz";
        let case = Case {
            data: &data_path,
            program: &program,
            grants: &grants,
            url,
            relative: "tool.tgz",
            expected: "0000000000000000000000000000000000000000000000000000000000000000",
            limit: 1024,
        };
        download(&case, &worker_cancel)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !fixture.path().join("urls.txt").exists() {
        assert!(Instant::now() < deadline, "fake curl never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    cancel.store(true, Ordering::SeqCst);
    let resumed = Instant::now();
    let error = worker.join().unwrap().unwrap_err();
    assert_eq!(error.kind(), Some("cancelled"), "{error}");
    assert!(resumed.elapsed() < Duration::from_secs(2));
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_download_host_that_resolves_private_is_refused_before_curl() {
    let fixture = Fixture::new("reply_body='payload'", &[("cdn.example.test", 1024)]);
    let expected = "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5";
    let cancel = Arc::new(AtomicBool::new(false));
    let root = crate::runtime::fs::roots::hold(fixture.data.path()).unwrap();
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let error = with_lookup(
        |_, _| Ok(vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))]),
        || {
            execute(
                &root,
                &fixture.grants,
                &url,
                Path::new("tool.tgz"),
                digest(expected).unwrap(),
                1024,
                &cancel,
            )
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("169.254.169.254"), "{error}");
    assert!(
        !fixture.root.path().join("urls.txt").exists(),
        "fake curl ran for a refused destination"
    );
    assert_eq!(names(fixture.data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_redirect_to_a_granted_host_that_resolves_private_is_refused_without_contacting_it() {
    let script = r#"if [ "$url" = 'https://a.example.test/start' ]; then status='302 Found'; location='https://b.example.test/file'; reply_body=''; fi"#;
    let fixture = Fixture::new(
        script,
        &[("a.example.test", 1024), ("b.example.test", 1024)],
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let root = crate::runtime::fs::roots::hold(fixture.data.path()).unwrap();
    let url = Url::parse("https://a.example.test/start").unwrap();
    let public = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
    let metadata = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));
    let error = with_lookup(
        move |host, _| {
            Ok(vec![if host == "a.example.test" {
                public
            } else {
                metadata
            }])
        },
        || {
            kg_core::http::with_test_curl(&fixture.program, || {
                execute(
                    &root,
                    &fixture.grants,
                    &url,
                    Path::new("tool.tgz"),
                    digest("0000000000000000000000000000000000000000000000000000000000000000")
                        .unwrap(),
                    1024,
                    &cancel,
                )
            })
        },
    )
    .unwrap_err();
    assert_redirect_refused(&fixture, &error);
}
