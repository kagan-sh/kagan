use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use kg_domain::{Op, OpResult, ThreadOp};
use serde_json::{Value, json};

use super::{answered, installed, open, probe_plugin, thread};

const FETCH_PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    try {
      const input = job.input || {};
      const response = await fetch(input.url, input.init);
      const buffer = await response.arrayBuffer();
      const bytes = new Uint8Array(buffer);
      reply(job.id, { text: JSON.stringify({
        status: response.status,
        ok: response.ok,
        url: response.url,
        text: new TextDecoder().decode(buffer),
        bytes: Array.from(bytes),
        header: response.headers.get("x-probe"),
      }) });
    } catch (error) {
      reply(job.id, { text: String(error), isError: true });
    }
  }
})();
"#;

fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    let mut content_length = 0usize;
    let mut header_end = None;
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                data.extend_from_slice(&buf[..read]);
                if header_end.is_none()
                    && let Some(index) = data.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    header_end = Some(index + 4);
                    let head = String::from_utf8_lossy(&data[..index]).to_ascii_lowercase();
                    content_length = head
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                }
                if let Some(end) = header_end
                    && data.len() >= end + content_length
                {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn response(status: &str, headers: &[(&str, String)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn serve_once(reply: impl FnOnce(&str) -> Vec<u8> + Send + 'static) -> (u16, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let request = read_request(&mut stream);
        let bytes = reply(&request);
        let _ = stream.write_all(&bytes);
        let _ = stream.flush();
        request
    });
    (port, handle)
}

fn fetch_plugin(cx: &mut TestAppContext, grant: Option<u16>) -> tempfile::TempDir {
    fetch_plugin_ports(cx, grant.into_iter().collect())
}

fn fetch_plugin_ports(cx: &mut TestAppContext, ports: Vec<u16>) -> tempfile::TempDir {
    let plugin = probe_plugin(&[], FETCH_PROBE);
    let path = plugin.path().join(crate::manifest::FILE);
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    if !ports.is_empty() {
        manifest["powers"]["fetch"] = Value::Array(
            ports
                .into_iter()
                .map(|port| {
                    json!({
                        "host": format!("http://127.0.0.1:{port}"),
                        "methods": ["GET", "POST"]
                    })
                })
                .collect(),
        );
    }
    std::fs::write(&path, manifest.to_string()).unwrap();
    open(cx, &[installed(plugin.path())]);
    plugin
}

fn fetch(cx: &mut TestAppContext, url: &str, init: Option<Value>) -> Result<Value, String> {
    let input = match init {
        Some(init) => json!({ "url": url, "init": init }),
        None => json!({ "url": url }),
    };
    let result = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input,
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = result else {
        panic!("not a tool reply")
    };
    if is_error {
        Err(text)
    } else {
        Ok(serde_json::from_str(&text).unwrap())
    }
}

#[gpui_kit::test]
fn fetch_runs_off_thread_and_obeys_the_active_policy(cx: &mut TestAppContext) {
    let (port, server) = serve_once(|_| {
        response(
            "200 OK",
            &[
                ("Content-Length", "5".to_owned()),
                ("X-Probe", "contract".to_owned()),
            ],
            b"hello",
        )
    });
    let _plugin = fetch_plugin(cx, Some(port));
    let answer = fetch(cx, &format!("http://127.0.0.1:{port}/probe"), None).unwrap();
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["text"], "hello");
    assert_eq!(answer["bytes"], json!([104, 101, 108, 108, 111]));
    assert_eq!(answer["header"], "contract");
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(
        request.contains("user-agent: kagan/"),
        "fetch must send kagan's user agent: {request}"
    );
}

#[gpui_kit::test]
fn fetch_lets_the_script_replace_the_user_agent(cx: &mut TestAppContext) {
    let (port, server) =
        serve_once(|_| response("200 OK", &[("Content-Length", "2".to_owned())], b"ok"));
    let _plugin = fetch_plugin(cx, Some(port));
    let answer = fetch(
        cx,
        &format!("http://127.0.0.1:{port}/agent"),
        Some(json!({ "headers": { "User-Agent": "quotes-app/2" } })),
    )
    .unwrap();
    assert_eq!(answer["text"], "ok");
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(
        request.contains("user-agent: quotes-app/2\r\n"),
        "{request}"
    );
    assert_eq!(request.matches("user-agent:").count(), 1, "{request}");
}

#[gpui_kit::test]
fn fetch_sends_a_post_string_body_and_custom_header(cx: &mut TestAppContext) {
    let (port, server) =
        serve_once(|_| response("200 OK", &[("Content-Length", "2".to_owned())], b"ok"));
    let _plugin = fetch_plugin(cx, Some(port));
    let answer = fetch(
        cx,
        &format!("http://127.0.0.1:{port}/submit"),
        Some(json!({
            "method": "POST",
            "headers": { "X-Custom": "value" },
            "body": "hello body"
        })),
    )
    .unwrap();
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["text"], "ok");
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /submit "), "{request}");
    let lower = request.to_ascii_lowercase();
    assert!(lower.contains("x-custom: value\r\n"), "{lower}");
    assert!(lower.contains("content-length: 10\r\n"), "{lower}");
    assert!(request.ends_with("hello body"), "{request}");
}

#[gpui_kit::test]
fn fetch_refuses_cross_origin_307_and_308_posts(cx: &mut TestAppContext) {
    for status in ["307 Temporary Redirect", "308 Permanent Redirect"] {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let target_port = target.local_addr().unwrap().port();
        let (port, server) = serve_once(move |_| {
            response(
                status,
                &[
                    ("Location", format!("http://127.0.0.1:{target_port}/target")),
                    ("Content-Length", "0".to_owned()),
                ],
                b"",
            )
        });
        let _plugin = fetch_plugin_ports(cx, vec![port, target_port]);
        let error = fetch(
            cx,
            &format!("http://127.0.0.1:{port}/start"),
            Some(json!({ "method": "POST", "body": "payload" })),
        )
        .unwrap_err();
        assert!(
            error.contains("cross-origin") && error.contains("POST"),
            "{status}: {error}"
        );
        assert!(
            matches!(
                target.accept(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
            ),
            "{status}: the cross-origin target was contacted"
        );
        server.join().unwrap();
    }
}

#[gpui_kit::test]
fn fetch_refuses_cross_origin_redirects_with_caller_headers(cx: &mut TestAppContext) {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let target_port = target.local_addr().unwrap().port();
    let (port, server) = serve_once(move |_| {
        response(
            "302 Found",
            &[
                ("Location", format!("http://127.0.0.1:{target_port}/target")),
                ("Content-Length", "0".to_owned()),
            ],
            b"",
        )
    });
    let _plugin = fetch_plugin_ports(cx, vec![port, target_port]);
    let error = fetch(
        cx,
        &format!("http://127.0.0.1:{port}/start"),
        Some(json!({ "headers": { "X-Api-Key": "secret" } })),
    )
    .unwrap_err();
    assert!(error.contains("request headers"), "{error}");
    assert!(
        matches!(
            target.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ),
        "the cross-origin target was contacted"
    );
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.contains("x-api-key: secret\r\n"), "{request}");
}

#[gpui_kit::test]
fn fetch_reauthorizes_every_redirect_target(cx: &mut TestAppContext) {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let target_port = target.local_addr().unwrap().port();
    let (port, server) = serve_once(move |_| {
        response(
            "302 Found",
            &[
                ("Location", format!("http://localhost:{target_port}/denied")),
                ("Content-Length", "0".to_owned()),
            ],
            b"",
        )
    });
    let _plugin = fetch_plugin(cx, Some(port));
    let error = fetch(cx, &format!("http://127.0.0.1:{port}/redirect"), None).unwrap_err();
    assert!(error.contains("redirect target is not allowed"), "{error}");
    assert!(
        matches!(
            target.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ),
        "the redirect target was contacted without a grant"
    );
    server.join().unwrap();
}

#[gpui_kit::test]
fn fetch_rejects_a_response_over_the_buffer_limit(cx: &mut TestAppContext) {
    const TOO_LARGE: usize = 8 * 1024 * 1024 + 1;
    let (port, server) = serve_once(|_| {
        let headers = [("Content-Length", TOO_LARGE.to_string())];
        let mut bytes = response("200 OK", &headers, &[]);
        bytes.extend(std::iter::repeat_n(b'x', TOO_LARGE));
        bytes
    });
    let _plugin = fetch_plugin(cx, Some(port));
    let error = fetch(cx, &format!("http://127.0.0.1:{port}/large"), None).unwrap_err();
    assert!(error.contains("8388608 byte limit"), "{error}");
    server.join().unwrap();
}

#[gpui_kit::test]
fn fetch_refuses_prohibited_headers_userinfo_and_ip_literals(cx: &mut TestAppContext) {
    let _plugin = fetch_plugin(cx, None);
    let bad_header = fetch(
        cx,
        "https://example.test/x",
        Some(json!({ "headers": { "Host": "evil.example" } })),
    )
    .unwrap_err();
    assert!(bad_header.contains("may not set `Host`"), "{bad_header}");
    let userinfo = fetch(cx, "https://user:pass@example.test/x", None).unwrap_err();
    assert!(userinfo.contains("must not carry userinfo"), "{userinfo}");
    let literal = fetch(cx, "https://192.0.2.1/x", None).unwrap_err();
    assert!(literal.contains("names an IP literal"), "{literal}");
    let ungranted = fetch(cx, "http://127.0.0.1:9/x", None).unwrap_err();
    assert!(ungranted.contains("is not granted"), "{ungranted}");
}

struct ProxyEnv {
    previous: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl ProxyEnv {
    fn set(proxy_url: &str) -> Self {
        let keys = [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
        ];
        let previous = keys
            .into_iter()
            .map(|key| (key, std::env::var_os(key)))
            .collect();
        for key in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            // SAFETY: nextest runs each test in its own process.
            unsafe { std::env::set_var(key, proxy_url) };
        }
        for key in ["NO_PROXY", "no_proxy"] {
            // SAFETY: nextest runs each test in its own process.
            unsafe { std::env::remove_var(key) };
        }
        Self { previous }
    }
}

impl Drop for ProxyEnv {
    fn drop(&mut self) {
        for (key, value) in self.previous.drain(..) {
            // SAFETY: nextest runs each test in its own process.
            unsafe {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

#[gpui_kit::test]
fn fetch_to_loopback_bypasses_http_proxy(cx: &mut TestAppContext) {
    let (origin_port, origin) =
        serve_once(|_| response("200 OK", &[("Content-Length", "2".to_owned())], b"ok"));
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    let hit = Arc::new(AtomicBool::new(false));
    let proxy_hit = hit.clone();
    let proxy_server = std::thread::spawn(move || {
        proxy.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline {
            match proxy.accept() {
                Ok((mut stream, _)) => {
                    proxy_hit.store(true, Ordering::SeqCst);
                    let mut buffer = [0u8; 1024];
                    let _ = stream.read(&mut buffer);
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return,
            }
        }
    });
    let _guard = ProxyEnv::set(&format!("http://127.0.0.1:{proxy_port}"));
    let _plugin = fetch_plugin(cx, Some(origin_port));
    let answer = fetch(cx, &format!("http://127.0.0.1:{origin_port}/direct"), None).unwrap();
    assert_eq!(answer["status"], 200);
    origin.join().unwrap();
    proxy_server.join().unwrap();
    assert!(
        !hit.load(Ordering::SeqCst),
        "HTTP_PROXY received a loopback request"
    );
}

#[test]
fn net_and_websocket_modules_are_not_provided() {
    for name in ["net", "websocket", "node:fs", "buffer", "zlib", "url"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.js"), format!("import \"{name}\";")).unwrap();
        let result = kg_script::Script::load(
            dir.path(),
            "main.js",
            kg_script::HostModules::new(),
            kg_script::Limits::default(),
        );
        match result {
            Err(kg_script::ScriptError::Module { specifier }) => assert_eq!(specifier, name),
            Err(error) => panic!("{name}: unexpected error {error:?}"),
            Ok(_) => panic!("{name}: must be refused"),
        }
        let proposed = kg_script::HostModules::new().module(kg_script::HostModule::new(name));
        let result = kg_script::Script::load(
            dir.path(),
            "main.js",
            proposed,
            kg_script::Limits::default(),
        );
        assert!(
            matches!(result, Err(kg_script::ScriptError::Config { .. })),
            "{name} cannot be registered as a host module"
        );
    }
}
