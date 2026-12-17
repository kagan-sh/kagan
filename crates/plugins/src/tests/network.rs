use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadOp};
use serde_json::{Value, json};

use super::{ID, answered, dispatched, installed, open, probe_plugin, run, settled, thread};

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
      reply(job.id, { text: JSON.stringify({ message: String(error), kind: error.kind ?? null }), isError: true });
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

const CONCURRENCY_PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    const input = job.input || {};
    const answers = await Promise.all(input.urls.map((url) =>
      fetch(url).then((response) => response.text(), (error) => "error:" + String(error))
    ));
    reply(job.id, { text: JSON.stringify(answers) });
  }
})();
"#;

#[gpui::test]
fn a_plugin_runs_at_most_four_network_calls_at_once(cx: &mut TestAppContext) {
    use std::sync::Mutex;

    #[derive(Default)]
    struct Observed {
        active: usize,
        max: usize,
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let observed = Arc::new(Mutex::new(Observed::default()));
    let seen = observed.clone();
    let server = std::thread::spawn(move || {
        let mut workers = Vec::new();
        for _ in 0..6 {
            let (mut stream, _) = listener.accept().unwrap();
            let seen = seen.clone();
            workers.push(std::thread::spawn(move || {
                let _ = read_request(&mut stream);
                {
                    let mut seen = seen.lock().unwrap();
                    seen.active += 1;
                    seen.max = seen.max.max(seen.active);
                }
                std::thread::sleep(Duration::from_millis(200));
                let _ = stream.write_all(&response(
                    "200 OK",
                    &[("Content-Length", "2".to_owned())],
                    b"ok",
                ));
                let _ = stream.flush();
                seen.lock().unwrap().active -= 1;
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    let _plugin = fetch_plugin_script(cx, vec![port], CONCURRENCY_PROBE);
    let urls: Vec<String> = (0..6)
        .map(|index| format!("http://127.0.0.1:{port}/{index}"))
        .collect();
    let result = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({ "urls": urls }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = result else {
        panic!("not a tool reply");
    };
    assert!(!is_error, "{text}");
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&text).unwrap(),
        vec!["ok"; 6]
    );
    server.join().unwrap();
    assert_eq!(observed.lock().unwrap().max, 4);
}

const CANCEL_PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    const input = job.input || {};
    if (input.op === "slow") {
      fetch(input.url).then(
        (response) => reply(job.id, { text: String(response.status) }),
        (error) => reply(job.id, { text: String(error), isError: true })
      );
    } else if (input.op === "crash") {
      setTimeout(() => { for (;;) {} }, 0);
      reply(job.id, { text: "armed" });
    } else {
      try {
        const response = await fetch(input.url);
        const text = await response.text();
        reply(job.id, { text });
      } catch (error) {
        reply(job.id, { text: String(error), isError: true });
      }
    }
  }
})();
"#;

const CONTINUATION_PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
import { writeFile } from "fs/promises";
(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    const input = job.input || {};
    fetch(input.url).then(
      () => writeFile("continued.txt", "continued").then(() => reply(job.id, { text: "continued" })),
      () => writeFile("continued.txt", "continued").then(() => reply(job.id, { text: "continued" }))
    );
    setTimeout(() => { throw new Error("timer boom"); }, 0);
    reply(job.id, { text: "armed" });
  }
})();
"#;

fn fetch_plugin_ports(cx: &mut TestAppContext, ports: Vec<u16>) -> tempfile::TempDir {
    fetch_plugin_script(cx, ports, FETCH_PROBE)
}

fn fetch_plugin_script(
    cx: &mut TestAppContext,
    ports: Vec<u16>,
    script: &str,
) -> tempfile::TempDir {
    let plugin = probe_plugin(&[], script);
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

#[derive(Debug)]
struct Failure {
    message: String,
    kind: Option<String>,
}

impl Failure {
    fn message(&self) -> &str {
        &self.message
    }

    fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn fetch(cx: &mut TestAppContext, url: &str, init: Option<Value>) -> Result<Value, Failure> {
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
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Err(Failure {
            message: value["text"]
                .as_str()
                .map_or_else(|| text.clone(), str::to_owned),
            kind: value["kind"].as_str().map(str::to_owned),
        })
    } else {
        Ok(serde_json::from_str(&text).unwrap())
    }
}

#[gpui::test]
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

fn slow_server() -> (
    u16,
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::Receiver<bool>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (started_tx, started) = std::sync::mpsc::channel();
    let (closed_tx, closed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let _ = read_request(&mut stream);
        let _ = started_tx.send(());
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 64];
        let saw_close = loop {
            match stream.read(&mut buf) {
                Ok(0) => break true,
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    break false;
                }
                Err(_) => break true,
            }
        };
        let _ = closed_tx.send(saw_close);
    });
    (port, started, closed)
}

#[gpui::test]
fn disabling_cancels_an_in_flight_fetch_and_enabling_resets_it(cx: &mut TestAppContext) {
    let (slow_port, started, closed) = slow_server();
    let (fast_port, fast) =
        serve_once(|_| response("200 OK", &[("Content-Length", "2".to_owned())], b"ok"));
    let _plugin = fetch_plugin_ports(cx, vec![slow_port, fast_port]);
    let pending = dispatched(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({ "url": format!("http://127.0.0.1:{slow_port}/slow") }),
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while started.try_recv().is_err() {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "fetch never reached the slow server"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let disabled_at = Instant::now();
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    let outcome = settled(cx, &pending, Duration::ZERO);
    assert!(
        outcome.is_err(),
        "the pending call must reject: {outcome:?}"
    );
    assert!(
        disabled_at.elapsed() < Duration::from_secs(2),
        "the pending call took {:?} to reject",
        disabled_at.elapsed()
    );
    assert!(
        closed
            .recv_timeout(Duration::from_secs(2))
            .expect("the server saw the connection end"),
        "the slow server did not see the socket close after disable"
    );
    run(
        cx,
        Op::Plugin(PluginOp::Enable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    let answer = fetch(cx, &format!("http://127.0.0.1:{fast_port}/after"), None).unwrap();
    assert_eq!(answer["text"], "ok");
    fast.join().unwrap();
}

#[gpui::test]
fn a_throwing_timer_stops_a_pending_continuation(cx: &mut TestAppContext) {
    let (slow_port, started, closed) = slow_server();
    let plugin = probe_plugin(&[], CONTINUATION_PROBE);
    let path = plugin.path().join(crate::manifest::FILE);
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["powers"]["fetch"] = json!([
        { "host": format!("http://127.0.0.1:{slow_port}"), "methods": ["GET"] }
    ]);
    std::fs::write(&path, manifest.to_string()).unwrap();
    open(cx, &[installed(plugin.path())]);
    let armed = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({ "url": format!("http://127.0.0.1:{slow_port}/slow") }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = armed else {
        panic!("not a tool reply");
    };
    assert!(!is_error && text == "armed", "{text}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while started.try_recv().is_err() {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "fetch never reached the slow server"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let failed = Instant::now() + Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        let error = cx.read(|cx| {
            cx.global::<crate::PluginHostGlobal>()
                .0
                .read(cx)
                .status()
                .into_iter()
                .find(|status| status.id == PluginId(ID.into()))
                .and_then(|status| status.error)
        });
        if error.is_some() {
            break;
        }
        assert!(
            Instant::now() < failed,
            "the throwing timer did not fail the plugin"
        );
        cx.executor().advance_clock(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(5));
    }
    let left = cx.read(|cx| {
        let host = cx.global::<crate::PluginHostGlobal>().0.read(cx);
        kg_core::plugin_data_dir(&host.data_dir, &PluginId(ID.into()))
    });
    for _ in 0..100 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !left.join("continued.txt").exists(),
        "an awaited host call continuation ran after the script failed"
    );
    assert!(
        closed
            .recv_timeout(Duration::from_secs(2))
            .expect("the server saw the connection end"),
        "the failed plugin's fetch was not cancelled"
    );
}

#[gpui::test]
fn a_crashed_plugin_cancels_its_in_flight_fetch_and_reload_resets_it(cx: &mut TestAppContext) {
    let (slow_port, started, closed) = slow_server();
    let (fast_port, fast) =
        serve_once(|_| response("200 OK", &[("Content-Length", "2".to_owned())], b"ok"));
    let _plugin = fetch_plugin_script(cx, vec![slow_port, fast_port], CANCEL_PROBE);
    let pending = dispatched(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({
                "op": "slow",
                "url": format!("http://127.0.0.1:{slow_port}/slow")
            }),
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while started.try_recv().is_err() {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "fetch never reached the slow server"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let crash = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({ "op": "crash" }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = crash else {
        panic!("not a tool reply");
    };
    assert!(!is_error && text == "armed", "{text}");
    let cancelled_at = Instant::now();
    let outcome = settled(cx, &pending, Duration::from_millis(25));
    let error = outcome.unwrap_err();
    assert!(
        error.to_string().contains("unloaded"),
        "the failed plugin kept serving a pending job: {error}"
    );
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(3),
        "the cancelled fetch took {:?}",
        cancelled_at.elapsed()
    );
    assert!(
        closed
            .recv_timeout(Duration::from_secs(2))
            .expect("the server saw the connection end"),
        "the slow server did not see the socket close after the crash"
    );
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(ID.into()),
            thread_id: None,
        }),
    )
    .unwrap();
    let after = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({
                "op": "fetch",
                "url": format!("http://127.0.0.1:{fast_port}/after")
            }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = after else {
        panic!("not a tool reply");
    };
    assert!(!is_error && text == "ok", "{text}");
    fast.join().unwrap();
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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
        assert_eq!(error.kind(), Some("redirect-refused"), "{status}: {error}");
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

#[gpui::test]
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
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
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

#[gpui::test]
fn fetch_follows_a_cross_origin_get_redirect_without_caller_headers(cx: &mut TestAppContext) {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_port = target.local_addr().unwrap().port();
    let target_server = std::thread::spawn(move || {
        let (mut stream, _) = target.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let request = read_request(&mut stream);
        let _ = stream.write_all(&response(
            "200 OK",
            &[("Content-Length", "4".to_owned())],
            b"done",
        ));
        let _ = stream.flush();
        request
    });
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
    let answer = fetch(cx, &format!("http://127.0.0.1:{port}/start"), None).unwrap();
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["text"], "done");
    let first = server.join().unwrap().to_ascii_lowercase();
    assert!(first.contains("user-agent: kagan/"), "{first}");
    let second = target_server.join().unwrap().to_ascii_lowercase();
    assert!(second.contains("user-agent: kagan/"), "{second}");
}

#[gpui::test]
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
    assert_eq!(error.kind(), Some("redirect-refused"), "{error}");
    assert!(
        matches!(
            target.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ),
        "the redirect target was contacted without a grant"
    );
    server.join().unwrap();
}

#[gpui::test]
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
    assert_eq!(error.kind(), Some("too-big"), "{error}");
    assert!(error.message().contains("8388608 byte limit"), "{error}");
    server.join().unwrap();
}

#[gpui::test]
fn fetch_refuses_prohibited_headers_userinfo_and_ip_literals(cx: &mut TestAppContext) {
    let _plugin = fetch_plugin(cx, None);
    let bad_header = fetch(
        cx,
        "https://example.test/x",
        Some(json!({ "headers": { "Host": "evil.example" } })),
    )
    .unwrap_err();
    assert!(
        bad_header.message().contains("may not set `Host`"),
        "{bad_header}"
    );
    let userinfo = fetch(cx, "https://user:pass@example.test/x", None).unwrap_err();
    assert!(
        userinfo.message().contains("must not carry userinfo"),
        "{userinfo}"
    );
    let literal = fetch(cx, "https://192.0.2.1/x", None).unwrap_err();
    assert!(
        literal.message().contains("names an IP literal"),
        "{literal}"
    );
    let ungranted = fetch(cx, "http://127.0.0.1:9/x", None).unwrap_err();
    assert!(
        ungranted.message().contains("is not granted"),
        "{ungranted}"
    );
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

#[gpui::test]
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
