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

#[test]
fn dest_stays_inside_the_data_folder() {
    for bad in ["..", "../x", "/abs", "a\\b", "a\0b", ""] {
        assert!(dest(bad).is_err(), "{bad:?}");
    }
    assert_eq!(dest("a/b.bin").unwrap(), PathBuf::from("a/b.bin"));
}

#[test]
fn max_bytes_over_the_hard_cap_is_refused_even_when_the_grant_is_lower() {
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let error = request_limit(&url, &grants, Some(HARD_MAX_DOWNLOAD_BYTES + 1)).unwrap_err();
    assert!(error.to_string().contains("hard cap"), "{error}");
    assert_eq!(request_limit(&url, &grants, Some(10)).unwrap(), 10);
}

#[test]
fn max_bytes_zero_is_refused_plainly() {
    let url = Url::parse("https://cdn.example.test/tool.tgz").unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let error = request_limit(&url, &grants, Some(0)).unwrap_err();
    let said = error.to_string();
    assert!(
        said.contains("maxBytes") && said.contains("at least 1"),
        "{said}"
    );
}

#[cfg(unix)]
fn fake_curl(dir: &tempfile::TempDir, behavior: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let program = dir.path().join("fake-curl");
    let args = dir.path().join("args.txt");
    let config = dir.path().join("config.txt");
    let urls = dir.path().join("urls.txt");
    let upload = dir.path().join("upload.bin");
    let script = format!(
        "#!/bin/sh
printf '%s\\n' \"$@\" > '{args}'
head_file=''
out_file=''
data_arg=''
while [ $# -gt 0 ]; do
  case \"$1\" in
    --dump-header) head_file=\"$2\"; shift 2 ;;
    --output) out_file=\"$2\"; shift 2 ;;
    --data-binary) data_arg=\"$2\"; shift 2 ;;
    *) shift ;;
  esac
done
cat > '{config}'
url=\"$(sed -n 's/^url = \"\\(.*\\)\"$/\\1/p' '{config}')\"
printf '%s\\n' \"$url\" >> '{urls}'
if [ -n \"$data_arg\" ]; then cp \"${{data_arg#@}}\" '{upload}'; fi
status='200 OK'
location=''
reply_body=''
exit_code=0
omit_length=0
{behavior}
if [ \"$exit_code\" != 0 ]; then exit \"$exit_code\"; fi
{{
  printf 'HTTP/1.1 %s\\r\\n' \"$status\"
  if [ -n \"$location\" ]; then printf 'Location: %s\\r\\n' \"$location\"; fi
  if [ \"$omit_length\" != 1 ]; then printf 'Content-Length: %s\\r\\n' \"$(printf '%s' \"$reply_body\" | wc -c | tr -d ' ')\"; fi
  printf '\\r\\n'
}} > \"$head_file\"
printf '%s' \"$reply_body\" > \"$out_file\"
",
        args = args.display(),
        config = config.display(),
        urls = urls.display(),
        upload = upload.display(),
        behavior = behavior,
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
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
fn download(case: &Case<'_>, cancel: &Arc<AtomicBool>) -> Result<HostValue, HostError> {
    let root = files::hold(case.data).unwrap();
    let url = Url::parse(case.url).unwrap();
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
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(&fixture, "reply_body='payload'");
    let data = tempfile::tempdir().unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let outcome = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://cdn.example.test/tool.tgz",
            relative: "nested/tool.tgz",
            expected: "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5",
            limit: 1024,
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(
        crate::area::from_host(&outcome),
        serde_json::json!({
            "bytes": 7,
            "sha256": "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5",
            "url": "https://cdn.example.test/tool.tgz",
        })
    );
    assert_eq!(
        std::fs::read(data.path().join("nested/tool.tgz")).unwrap(),
        b"payload"
    );
    assert_eq!(names(data.path()), ["nested/tool.tgz"]);
    let args = std::fs::read_to_string(fixture.path().join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert!(args.contains(&"--fail"), "{args:?}");
    assert_eq!(flag_value(&args, "--speed-limit"), Some("1"), "{args:?}");
    assert_eq!(flag_value(&args, "--speed-time"), Some("60"), "{args:?}");
    let max_time: f64 = flag_value(&args, "--max-time")
        .expect("max-time")
        .parse()
        .unwrap();
    assert!((590.0..=600.0).contains(&max_time), "{args:?}");
    assert_eq!(
        flag_value(&args, "--max-filesize"),
        Some("1025"),
        "{args:?}"
    );
}

#[cfg(unix)]
fn flag_value<'a>(args: &'a [&'a str], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1])
}

#[cfg(unix)]
#[test]
fn a_sha_mismatch_removes_the_temp_and_leaves_no_destination() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(&fixture, "reply_body='payload'");
    let data = tempfile::tempdir().unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let error = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://cdn.example.test/tool.tgz",
            relative: "tool.tgz",
            expected: "0000000000000000000000000000000000000000000000000000000000000000",
            limit: 1024,
        },
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn an_over_limit_body_aborts_and_cleans_up() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(&fixture, "omit_length=1\nreply_body='0123456789abcdef'");
    let data = tempfile::tempdir().unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let error = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://cdn.example.test/tool.tgz",
            relative: "tool.tgz",
            expected: "9f9f5111f7b27a781f1f1ddde5ebc2dd2b796bfc7365c9c28b548e564176929f",
            limit: 8,
        },
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_redirect_reauthorizes_and_lowers_the_byte_cap_to_the_next_grant() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(
        &fixture,
        r#"case "$url" in
  https://a.example.test/start) status='302 Found'; location='https://b.example.test/file'; reply_body='' ;;
  https://b.example.test/file) reply_body='0123456789abcdef' ;;
esac"#,
    );
    let data = tempfile::tempdir().unwrap();
    let grants = vec![
        Download {
            host: "a.example.test".into(),
            max_bytes: 1024,
        },
        Download {
            host: "b.example.test".into(),
            max_bytes: 8,
        },
    ];
    let cancel = Arc::new(AtomicBool::new(false));
    let error = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://a.example.test/start",
            relative: "tool.tgz",
            expected: "9f9f5111f7b27a781f1f1ddde5ebc2dd2b796bfc7365c9c28b548e564176929f",
            limit: 1024,
        },
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("8 byte limit"), "{error}");
    assert_eq!(names(data.path()), Vec::<String>::new());
    let urls = std::fs::read_to_string(fixture.path().join("urls.txt")).unwrap();
    assert_eq!(
        urls.lines().collect::<Vec<_>>(),
        [
            "https://a.example.test/start",
            "https://b.example.test/file",
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_redirect_to_an_ungranted_host_is_refused_without_contacting_it() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(
        &fixture,
        r#"if [ "$url" = 'https://a.example.test/start' ]; then status='302 Found'; location='https://other.example.test/file'; reply_body=''; fi"#,
    );
    let data = tempfile::tempdir().unwrap();
    let grants = vec![Download {
        host: "a.example.test".into(),
        max_bytes: 1024,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let error = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://a.example.test/start",
            relative: "tool.tgz",
            expected: "0000000000000000000000000000000000000000000000000000000000000000",
            limit: 1024,
        },
        &cancel,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("redirect target is not allowed"),
        "{error}"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.path().join("urls.txt"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["https://a.example.test/start"]
    );
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_non_success_status_leaves_no_destination_or_temp() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(&fixture, "status='404 Not Found'; reply_body='missing'");
    let data = tempfile::tempdir().unwrap();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let error = download(
        &Case {
            data: data.path(),
            program: &program,
            grants: &grants,
            url: "https://cdn.example.test/tool.tgz",
            relative: "tool.tgz",
            expected: "0000000000000000000000000000000000000000000000000000000000000000",
            limit: 1024,
        },
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("HTTP 404"), "{error}");
    assert_eq!(names(data.path()), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn cancelling_an_in_flight_download_kills_curl_and_cleans_up() {
    let fixture = tempfile::tempdir().unwrap();
    let program = fake_curl(&fixture, "exec sleep 30");
    let data = tempfile::tempdir().unwrap();
    let data_path = data.path().to_path_buf();
    let grants = vec![Download {
        host: "cdn.example.test".into(),
        max_bytes: 1024,
    }];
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
    assert!(error.to_string().contains("cancelled"), "{error}");
    assert!(resumed.elapsed() < Duration::from_secs(2));
    assert_eq!(names(data.path()), Vec::<String>::new());
}
