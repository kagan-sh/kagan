use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use kg_core::Workspace;
use kg_domain::{EventKind, Op, OpError, OpResult, PluginId, PluginOp, ThreadOp, Timestamp};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{
    Port, Sweep, answered, dispatched, emit_events, free_port, home, installed_at, open_kept,
    plugin_dir, point_at, read_manifest, run, thread, unique,
};

const CONTRACT: &str = "dev.test.contract";
const CALLER: &str = "dev.test.caller";

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/contract")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(path, target).unwrap();
        }
    }
}

struct Fixture {
    _plugin: TempDir,
    _port: Option<Port>,
    root: PathBuf,
    read_root: PathBuf,
    _sweep: Sweep,
}

struct Opened {
    fixture: Fixture,
    data_dir: PathBuf,
    _caller: Option<TempDir>,
}

impl Opened {
    fn plugin_data(&self) -> PathBuf {
        kg_core::plugin_data_dir(&self.data_dir, &PluginId(CONTRACT.into()))
    }

    fn marker(&self, name: &str) -> PathBuf {
        self.plugin_data()
            .join("markers")
            .join(format!("{name}.json"))
    }
}

fn materialize(port: u16, hold: Option<Port>) -> Fixture {
    let read_name = unique("contract-read");
    let read_root = home().join(&read_name);
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::write(read_root.join("read.txt"), "from-read-root").unwrap();
    let sweep = Sweep(read_root.clone());
    let plugin = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(plugin.path()).unwrap();
    copy_tree(&fixture_dir(), &root);
    let manifest = root.join(crate::manifest::FILE);
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text
        .replace("__PORT__", &port.to_string())
        .replace("__READ__", &read_name);
    std::fs::write(manifest, text).unwrap();
    Fixture {
        _plugin: plugin,
        _port: hold,
        root,
        read_root,
        _sweep: sweep,
    }
}

fn materialize_free() -> Fixture {
    let port = free_port();
    let number = port.number();
    materialize(number, Some(port))
}

fn caller_plugin() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("schemas")).unwrap();
    std::fs::write(
        root.join("schemas/input.json"),
        json!({ "type": "object" }).to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join(crate::manifest::FILE),
        json!({
            "id": CALLER,
            "name": "Caller",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "entry.js",
            "powers": { "calls": [CONTRACT] },
            "exports": ["echo"],
            "tools": [{
                "name": "caller",
                "description": "Call the contract plugin",
                "input": "schemas/input.json",
                "scope": "all"
            }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/contract-caller/entry.js"),
        root.join("entry.js"),
    )
    .unwrap();
    dir
}

struct TestServer {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(body: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let failure = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_requests = requests.clone();
        let thread_failure = failure.clone();
        let thread_stop = stop.clone();
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let deadline = Instant::now() + Duration::from_secs(5);
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 1024];
                        let mut complete = false;
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(read) => {
                                    request.extend_from_slice(&buffer[..read]);
                                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                        complete = true;
                                        break;
                                    }
                                }
                                Err(error)
                                    if matches!(
                                        error.kind(),
                                        std::io::ErrorKind::WouldBlock
                                            | std::io::ErrorKind::TimedOut
                                            | std::io::ErrorKind::Interrupted
                                    ) =>
                                {
                                    if Instant::now() >= deadline {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        if !complete {
                            let message = format!(
                                "test server accepted an incomplete request ({} bytes): {:?}",
                                request.len(),
                                String::from_utf8_lossy(&request)
                            );
                            let mut failure = thread_failure.lock().unwrap();
                            if failure.is_none() {
                                *failure = Some(message);
                            }
                            continue;
                        }
                        thread_requests
                            .lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&request).into_owned());
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nX-Contract: contract\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            requests,
            failure,
            stop,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<String> {
        let failure = self.failure.lock().unwrap().clone();
        if let Some(failure) = failure {
            panic!("{failure}");
        }
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn test_server_records_an_incomplete_request_as_a_failure() {
    let server = TestServer::start("contract-ok");
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    for _ in 0..1000 {
        if let Some(failure) = server.failure.lock().unwrap().clone() {
            assert!(
                failure.contains("incomplete request"),
                "unexpected failure: {failure}"
            );
            assert!(server.requests.lock().unwrap().is_empty());
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the test server did not record the incomplete request");
}

#[test]
fn test_server_waits_past_a_read_timeout_for_the_rest_of_the_request() {
    let server = TestServer::start("contract-ok");
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    stream.write_all(b"X-Contract: request\r\n\r\n").unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.contains("contract-ok"), "{response}");
    let sent = server.requests();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].to_ascii_lowercase().contains("x-contract: request"),
        "{}",
        sent[0]
    );
}

fn open_contract(cx: &mut TestAppContext, fixture: Fixture, with_caller: bool) -> Opened {
    let data = tempfile::tempdir().unwrap();
    let data_dir = dunce::canonicalize(data.path()).unwrap();
    let mut plugins = vec![installed_at(&fixture.root)];
    let caller = with_caller.then(caller_plugin);
    if let Some(caller) = &caller {
        plugins.push(installed_at(caller.path()));
    }
    open_kept(cx, &data_dir, data, &plugins);
    Opened {
        fixture,
        data_dir,
        _caller: caller,
    }
}

fn raw_tool(cx: &mut TestAppContext, input: Value) -> Result<OpResult, OpError> {
    super::answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "contract".into(),
            input,
        }),
    )
}

fn tool(cx: &mut TestAppContext, probe: &str, extra: Value) -> Value {
    let mut input = json!({ "probe": probe });
    if let Value::Object(extra) = extra {
        input.as_object_mut().unwrap().extend(extra);
    }
    let result = raw_tool(cx, input).unwrap();
    let OpResult::ToolReply { text, is_error } = result else {
        panic!("not a tool reply");
    };
    assert!(!is_error, "{probe} failed: {text}");
    serde_json::from_str(&text).unwrap()
}

fn assert_ok(value: &Value, key: &str) {
    assert_eq!(value[key]["status"], "ok", "{key}: {value}");
}

fn assert_error(value: &Value, key: &str) {
    assert_eq!(value[key]["status"], "error", "{key}: {value}");
}

fn wait_for_file(cx: &mut TestAppContext, path: &Path) -> String {
    for _ in 0..4000 {
        cx.run_until_parked();
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{} was never written", path.display());
}

fn settle_long(
    cx: &mut TestAppContext,
    receive: &async_channel::Receiver<Result<OpResult, OpError>>,
) -> Result<OpResult, OpError> {
    for _ in 0..4000 {
        cx.run_until_parked();
        if let Ok(result) = receive.try_recv() {
            return result;
        }
        cx.executor().advance_clock(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer")
}

fn reload_contract(cx: &mut TestAppContext) {
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(CONTRACT.into()),
            thread_id: None,
        }),
    )
    .unwrap();
}

fn command_op(command: &str) -> Op {
    Op::Plugin(PluginOp::Command {
        id: PluginId(CONTRACT.into()),
        command: command.into(),
        thread_id: None,
        project_id: None,
    })
}

fn assert_byte_list(value: &Value, len: usize) {
    let bytes = value.as_array().unwrap();
    assert_eq!(bytes.len(), len);
    for byte in bytes {
        assert!(byte.as_u64().is_some_and(|byte| byte <= 255));
    }
}

fn non_empty(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn assert_crypto_and_encoding(runtime: &Value) {
    assert_eq!(runtime["crypto"]["length"], 16);
    assert_byte_list(&runtime["crypto"]["bytes"], 16);
    assert_byte_list(&runtime["crypto"]["randomValues"], 16);
    let uuid = runtime["crypto"]["uuid"].as_str().unwrap();
    let uuid_again = runtime["crypto"]["uuidAgain"].as_str().unwrap();
    assert_eq!(uuid.len(), 36, "{runtime}");
    assert_eq!(uuid_again.len(), 36, "{runtime}");
    assert_ne!(uuid, uuid_again, "{runtime}");
    let random_hex = runtime["crypto"]["randomHex"].as_str().unwrap();
    assert_eq!(random_hex.len(), 16, "{runtime}");
    assert!(
        random_hex
            .chars()
            .all(|character| character.is_ascii_hexdigit()),
        "{runtime}"
    );
    assert_eq!(
        runtime["crypto"]["sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(runtime["encoding"]["bytes"], json!([104, 195, 169]));
    assert_eq!(runtime["encoding"]["text"], "hé");
    assert_eq!(runtime["encoding"]["fatalRejected"], true);
}

fn assert_timers_and_url(runtime: &Value) {
    assert_eq!(runtime["url"]["hostname"], "example.test");
    assert_eq!(runtime["url"]["pathname"], "/a");
    assert_eq!(runtime["url"]["param"], "1");
    assert_eq!(runtime["url"]["params"], "2");
    assert_eq!(runtime["timer"], "fired");
    assert_eq!(runtime["cancelledFired"], false);
    assert_eq!(runtime["intervalTicks"], 2);
    assert_eq!(runtime["ticksAfterStop"], 2);
    assert_eq!(runtime["microtaskOrder"], json!(["sync", "microtask"]));
    assert_eq!(runtime["consoleReady"], true);
}

fn assert_runtime_probe(runtime: &Value, opened: &Opened) {
    assert_eq!(runtime["pluginId"], CONTRACT);
    assert_eq!(runtime["settings"], json!({ "greeting": "hello" }));
    assert_eq!(runtime["env"], json!([]));
    assert_crypto_and_encoding(runtime);
    assert_timers_and_url(runtime);
    assert_eq!(runtime["threadOnScreen"], false);
    assert!(runtime["context"].is_object(), "{runtime}");
    assert!(runtime["theme"].is_object(), "{runtime}");
    let process = &runtime["process"];
    assert!(non_empty(&process["platform"]));
    assert!(non_empty(&process["arch"]));
    assert_eq!(
        std::fs::canonicalize(process["dataDir"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(opened.plugin_data()).unwrap()
    );
    let log = std::fs::read_to_string(kg_core::plugin_log_file(
        &opened.data_dir,
        &PluginId(CONTRACT.into()),
    ))
    .unwrap();
    assert!(log.contains("contract log"), "{log}");
}

#[gpui::test]
fn the_fixture_checks_and_its_runtime_identity_works(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    assert_eq!(
        super::check_plugin(&fixture.root).unwrap(),
        Vec::<String>::new()
    );
    let opened = open_contract(cx, fixture, false);
    let runtime = tool(cx, "runtime", Value::Null);
    assert_runtime_probe(&runtime, &opened);
}

#[gpui::test]
fn the_standard_path_and_os_helpers_work(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let _opened = open_contract(cx, fixture, false);
    let runtime = tool(cx, "runtime", Value::Null);
    let path = &runtime["path"];
    assert_eq!(path["join"], format!("a{}b", std::path::MAIN_SEPARATOR));
    assert_eq!(path["dirname"], "/a");
    assert_eq!(path["basename"], "b.txt");
    assert_eq!(path["extname"], ".txt");
    assert!(path["resolve"].as_str().is_some_and(|p| !p.is_empty()));
    assert!(path["relative"].as_str().is_some_and(|p| !p.is_empty()));
    assert!(path["sep"].as_str().is_some_and(|p| !p.is_empty()));
    let os = &runtime["os"];
    assert!(os["platform"].as_str().is_some_and(|p| !p.is_empty()));
    assert!(os["homedir"].as_str().is_some_and(|p| !p.is_empty()));
    let legacy = runtime["legacy"].as_bool().expect("legacy flag");
    if legacy {
        assert!(os["tmpdir"].is_null() || os["tmpdir"].as_str().is_some_and(|p| !p.is_empty()));
        assert!(os["arch"].is_null() || os["arch"].as_str().is_some_and(|p| !p.is_empty()));
    } else {
        assert!(
            os["tmpdir"].as_str().is_some_and(|p| !p.is_empty()),
            "new host must provide os.tmpdir: {runtime}"
        );
        assert!(
            os["arch"].as_str().is_some_and(|p| !p.is_empty()),
            "new host must provide os.arch: {runtime}"
        );
    }
    assert!(matches!(os["eol"].as_str(), Some("\n" | "\r\n")));
}

#[gpui::test]
fn the_host_surface_round_trips_and_refuses_what_is_not_granted(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, true);
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let labels = seen.clone();
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.on_event(move |event| {
            use crate::HostUiEvent::{
                ChatDraft, Comment, LoadPage, OpenNewThread, OpenPanel, OpenThread, PostPage, Toast,
            };
            let (label, reply) = match event {
                OpenThread { reply, .. } => ("openThread", reply),
                OpenNewThread { reply, .. } => ("openNewThread", reply),
                OpenPanel { reply, .. } => ("openPanel", reply),
                Toast { reply, .. } => ("toast", reply),
                Comment { reply, .. } => ("addComment", reply),
                PostPage { reply, .. } => ("postPage", reply),
                LoadPage { reply, .. } => ("loadPage", reply),
                ChatDraft { reply, .. } => {
                    labels.lock().unwrap().push("chatDraft".to_owned());
                    let _ = reply.try_send(Ok(String::new()));
                    return;
                }
            };
            labels.lock().unwrap().push(label.to_owned());
            let _ = reply.try_send(Ok(()));
        });
    });

    let host = tool(cx, "host", Value::Null);
    for key in [
        "log",
        "openThread",
        "openNewThread",
        "openPanel",
        "toast",
        "addComment",
    ] {
        assert_ok(&host, key);
    }
    for key in [
        "openUrl",
        "writeClipboardPng",
        "setStatus",
        "setStatusHide",
        "call",
        "openNewThreadMissing",
    ] {
        assert_error(&host, key);
    }
    let missing = host["openNewThreadMissing"]["error"]
        .as_str()
        .expect("missing project error");
    assert!(missing.contains("project does not exist"), "{missing}");
    assert_eq!(host["pluginId"], CONTRACT);
    assert_eq!(host["settings"], json!({ "greeting": "hello" }));
    assert_eq!(host["threadOnScreen"], false);
    assert!(host["context"].is_object(), "{host}");
    assert!(host["theme"].is_object(), "{host}");
    let labels = seen.lock().unwrap().clone();
    for expected in [
        "openThread",
        "openNewThread",
        "openPanel",
        "toast",
        "addComment",
    ] {
        assert!(labels.iter().any(|label| label == expected), "{labels:?}");
    }

    tool(cx, "context-wait", Value::Null);
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.update(cx, |ui, _| ui.wake(&PluginId(CONTRACT.into())));
    });
    let mut changed = Value::Null;
    for _ in 0..200 {
        cx.run_until_parked();
        changed = tool(cx, "context-check", Value::Null)["value"].clone();
        if !changed.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(changed, Value::Null, "onContextChanged never resolved");
    assert!(changed.is_object(), "{changed}");
    assert!(!opened.data_dir.as_os_str().is_empty());
}

#[gpui::test]
fn the_status_surface_accepts_an_item_and_hides_it(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let manifest_path = fixture.root.join(crate::manifest::FILE);
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["ui"]["status"] = json!({ "title": "Contract", "command": "ping" });
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();
    let _opened = open_contract(cx, fixture, false);
    let status = tool(cx, "status", Value::Null);
    assert_ok(&status, "set");
    assert_ok(&status, "hide");
}

#[gpui::test]
fn the_threads_surface_answers_every_function(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let mut store = kg_store::Store::open(opened.data_dir.join("kagan.sqlite3")).unwrap();
    store
        .append_events(&thread(), Timestamp(1), [EventKind::Idle])
        .unwrap();
    drop(store);

    let threads = tool(cx, "threads", Value::Null);
    let keys: Vec<&str> = threads
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected = [
        "archive",
        "changes",
        "diff",
        "environment",
        "events",
        "get",
        "list",
        "markRead",
        "metadata",
        "output",
        "project",
        "projects",
        "remove",
        "rename",
        "restoreEnvironment",
        "send",
        "setMetadata",
        "setPinned",
        "sidebar",
        "spawn",
        "startAgain",
        "stop",
        "unarchive",
        "wait",
        "waitEvent",
    ];
    for key in expected {
        assert!(keys.contains(&key), "{key} missing from {keys:?}");
    }
    for key in [
        "archive",
        "events",
        "get",
        "list",
        "markRead",
        "metadata",
        "project",
        "projects",
        "rename",
        "setMetadata",
        "setPinned",
        "sidebar",
        "stop",
        "unarchive",
        "wait",
        "waitEvent",
    ] {
        assert_ok(&threads, key);
    }
    assert_eq!(threads["sidebar"]["value"]["projects"], true);
    assert_eq!(threads["sidebar"]["value"]["threads"], true);
    assert_eq!(threads["sidebar"]["value"]["indicators"], true);
    assert_eq!(threads["metadata"]["value"], json!({ "contract": true }));
    assert_eq!(threads["rename"]["value"]["title"], "Contract renamed");
    assert!(threads["events"]["value"].is_array(), "{threads}");
    assert_eq!(threads["waitEvent"]["value"]["type"], "idle");
    assert_eq!(threads["wait"]["value"], "exited");
    assert_eq!(threads["project"]["value"]["id"], "prj_test");
    for key in [
        "changes",
        "diff",
        "environment",
        "output",
        "remove",
        "restoreEnvironment",
        "send",
        "spawn",
        "startAgain",
    ] {
        assert_error(&threads, key);
    }
}

fn probed_contract(
    cx: &mut TestAppContext,
    probe: &str,
) -> (Opened, async_channel::Receiver<Result<OpResult, OpError>>) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let receive = dispatched(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "contract".into(),
            input: json!({ "probe": probe }),
        }),
    );
    (opened, receive)
}

fn assert_budget_not_caught(cx: &mut TestAppContext, opened: &Opened, marker: &str) {
    assert!(
        !opened.marker(marker).exists(),
        "the slice budget interruption was catchable in script"
    );
    reload_contract(cx);
    tool(cx, "runtime", Value::Null);
    assert_eq!(run(cx, command_op("ping")).unwrap(), OpResult::Done);
}

#[gpui::test]
fn the_ask_function_raises_a_question_and_returns_the_answer(cx: &mut TestAppContext) {
    let (_opened, receive) = probed_contract(cx, "ask");
    let mut answered = false;
    for _ in 0..4000 {
        cx.run_until_parked();
        if !answered
            && let Ok(OpResult::Interactions(open)) =
                run(cx, Op::Thread(ThreadOp::Interactions { id: thread() }))
            && open.iter().any(|asked| asked.fields.is_some())
        {
            answered = true;
            super::answer(cx, "yes");
        }
        if let Ok(result) = receive.try_recv() {
            let OpResult::ToolReply { text, is_error } = result.unwrap() else {
                panic!("not a tool reply");
            };
            assert!(!is_error, "{text}");
            let value: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["answer"]["option"], "yes");
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("ask never answered");
}

#[gpui::test]
fn the_chat_surface_refuses_a_terminal_thread(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let _opened = open_contract(cx, fixture, false);
    let chat = tool(cx, "chat", Value::Null);
    for key in [
        "items",
        "waitItem",
        "approvals",
        "send",
        "cancel",
        "draft",
        "setDraft",
    ] {
        assert_error(&chat, key);
    }
}

#[gpui::test]
fn the_database_process_and_files_surfaces_work(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let database = tool(cx, "database", Value::Null);
    for key in ["migrate", "migrateAgain", "run", "transaction", "query"] {
        assert_ok(&database, key);
    }
    assert_eq!(
        database["query"]["value"],
        json!([{ "text": "kept" }, { "text": "tx" }])
    );

    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/C", "echo contract"])
    } else {
        ("sh", vec!["-c", "printf contract"])
    };
    let process = tool(cx, "process", json!({ "program": program, "args": args }));
    assert_ok(&process, "run");
    assert_eq!(process["run"]["value"]["exitCode"], 0);
    assert!(
        process["run"]["value"]["stdout"]
            .as_str()
            .is_some_and(|text| text.contains("contract")),
        "{process}"
    );
    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/C", "echo %CONTRACT_ENV%"])
    } else {
        ("sh", vec!["-c", "printf '%s' \"$CONTRACT_ENV\""])
    };
    let env = tool(cx, "process", json!({ "program": program, "args": args }));
    assert_ok(&env, "run");
    assert!(
        env["run"]["value"]["stdout"]
            .as_str()
            .is_some_and(|text| text.trim() == "contract-env"),
        "{env}"
    );

    let read_root = opened.fixture.read_root.display().to_string();
    let files = tool(cx, "files", json!({ "readRoot": read_root }));
    assert_ok(&files, "read");
    assert_eq!(files["read"]["value"]["text"], "from-read-root");
    assert_ok(&files, "list");
    let listed = files["list"]["value"].as_array().unwrap();
    assert!(
        listed.iter().any(|entry| entry["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("read.txt"))),
        "{files}"
    );
}

#[gpui::test]
fn filesystem_access_is_confined_to_the_grants(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let read_root = fixture.read_root.clone();
    let plugin_root = fixture.root.clone();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "secret-outside").unwrap();
    std::fs::write(read_root.join("..").join("outside.txt"), "outside-root").unwrap();
    point_at(&read_root.join("escape"), outside.path());

    let opened = open_contract(cx, fixture, false);
    let data = opened.plugin_data();
    let escape_write = data.parent().unwrap().join("escape-write.txt");
    let results = tool(
        cx,
        "fs",
        json!({
            "readRoot": read_root.display().to_string(),
            "pluginRoot": plugin_root.display().to_string(),
            "escapeReadPath": read_root.join("..").join("outside.txt").display().to_string(),
            "escapeWritePath": escape_write.display().to_string(),
            "symlinkPath": read_root.join("escape").join("secret.txt").display().to_string(),
        }),
    );
    for key in [
        "existsBefore",
        "writeFile",
        "existsAfter",
        "readFile",
        "stat",
        "mkdir",
        "readdir",
        "rename",
        "readRenamed",
        "unlink",
        "readRoot",
        "readPlugin",
    ] {
        assert_ok(&results, key);
    }
    assert_eq!(results["existsBefore"]["value"], false);
    assert_eq!(results["existsAfter"]["value"], true);
    assert_eq!(results["readFile"]["value"], "written");
    let stat = &results["stat"]["value"];
    assert_eq!(stat["isFile"], true);
    assert_eq!(stat["isDirectory"], false);
    assert_eq!(stat["size"], 7);
    assert!(
        stat["mtimeMs"].as_f64().is_some_and(|mtime| mtime > 0.0),
        "fs.stat mtimeMs must be a positive number: {stat}"
    );
    assert_eq!(results["readRenamed"]["value"], "written");
    assert_eq!(results["readRoot"]["value"], "from-read-root");
    let listed = results["readdir"]["value"].as_array().unwrap();
    assert!(listed.iter().any(|entry| entry == "nested"), "{results}");

    for key in ["writePlugin", "dotdotRead", "dotdotWrite", "symlinkRead"] {
        assert_error(&results, key);
    }
    assert!(!plugin_root.join("should-not-exist.txt").exists());
    assert!(!escape_write.exists());
}

#[gpui::test]
fn the_programs_surface_lists_saves_and_removes(cx: &mut TestAppContext) {
    let (_opened, receive) = probed_contract(cx, "programs");
    for _ in 0..4000 {
        cx.run_until_parked();
        if cx.read(|cx| Workspace::global(cx).read(cx).approvals().next().is_some()) {
            super::answer_standalone(cx, "approve");
        }
        if let Ok(result) = receive.try_recv() {
            let result = result.unwrap();
            let OpResult::ToolReply { text, is_error } = result else {
                panic!("not a tool reply");
            };
            assert!(!is_error, "{text}");
            let value: Value = serde_json::from_str(&text).unwrap();
            assert_ok(&value, "list");
            assert!(value["list"]["value"].is_array(), "{value}");
            assert_ok(&value, "save");
            assert_ok(&value, "afterSave");
            assert_eq!(value["afterSave"]["value"]["label"], "Contract Agent");
            assert_eq!(value["afterSave"]["value"]["source"], "saved");
            assert_eq!(value["afterSave"]["value"]["acp"], true);
            assert_ok(&value, "remove");
            assert_ok(&value, "afterRemove");
            assert_eq!(value["afterRemove"]["value"], false);
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("programs probe never answered");
}

#[gpui::test]
fn the_downloads_surface_is_registered_and_checks_its_input(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let _opened = open_contract(cx, fixture, false);
    let downloads = tool(cx, "downloads", Value::Null);
    assert_error(&downloads, "invalidDestination");
    assert_error(&downloads, "invalidSha");
    assert!(
        downloads["invalidSha"]["error"]
            .as_str()
            .is_some_and(|error| error.contains("64 hex") && !error.contains("maxBytes")),
        "download options with maxBytes must reach sha256 validation: {downloads}"
    );
}

#[gpui::test]
fn fetch_is_granted_only_for_the_declared_loopback_port(cx: &mut TestAppContext) {
    let granted = TestServer::start("contract-ok");
    let other = TestServer::start("other-ok");
    let ip = TestServer::start("ip-ok");
    let fixture = materialize(granted.port, None);
    let opened = open_contract(cx, fixture, false);
    let results = tool(
        cx,
        "fetch",
        json!({
            "granted": format!("http://127.0.0.1:{}/contract", granted.port),
            "other": format!("http://localhost:{}/contract", other.port),
            "ip": format!("http://127.0.0.1:{}/contract", ip.port),
        }),
    );
    assert_ok(&results, "granted");
    let answer = &results["granted"]["value"];
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["text"], "contract-ok");
    assert_eq!(
        answer["bytes"],
        json!("contract-ok".bytes().collect::<Vec<u8>>())
    );
    assert!(
        answer["header"].is_null() || answer["header"] == "contract",
        "{results}"
    );
    let sent = granted.requests();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].to_ascii_lowercase().contains("x-contract: request"),
        "{}",
        sent[0]
    );
    assert_error(&results, "other");
    assert_error(&results, "ip");
    assert!(other.requests().is_empty(), "ungranted port was contacted");
    assert!(ip.requests().is_empty(), "ip-literal port was contacted");
    assert!(!opened.data_dir.as_os_str().is_empty());
}

#[gpui::test]
fn local_storage_survives_a_reload(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let written = tool(
        cx,
        "storage-write",
        json!({ "value": "kept across reload" }),
    );
    assert!(written["removed"].is_null(), "{written}");
    assert!(written["cleared"].is_null(), "{written}");
    assert_eq!(written["value"], "kept across reload");
    assert_eq!(written["overValueRejected"], true, "{written}");
    assert_eq!(written["filePresent"], true, "{written}");
    wait_for_file(cx, &opened.marker("storage"));

    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(CONTRACT.into()),
            thread_id: None,
        }),
    )
    .unwrap();
    let read = tool(cx, "storage-read", Value::Null);
    assert_eq!(read["value"], "kept across reload");
}

#[gpui::test]
fn tool_cli_command_and_instruct_jobs_are_handled(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let failed = raw_tool(cx, json!({ "probe": "fail" })).unwrap();
    let OpResult::ToolReply { text, is_error } = failed else {
        panic!("not a tool reply");
    };
    assert!(is_error, "{text}");
    let cwd = opened.fixture.root.clone();
    let cli = run(
        cx,
        Op::Plugin(PluginOp::Cli {
            name: "contract".into(),
            command: "run".into(),
            argv: vec!["a".into(), "b".into()],
            cwd: cwd.clone(),
            thread_id: None,
            project_id: None,
        }),
    )
    .unwrap();
    let OpResult::Cli {
        exit_code,
        stdout,
        stderr,
    } = cli
    else {
        panic!("not a CLI result");
    };
    assert_eq!(exit_code, 0);
    assert_eq!(stderr, "");
    let printed: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(printed["command"], "run");
    assert_eq!(printed["argv"], json!(["a", "b"]));
    assert_eq!(printed["cwd"], cwd.display().to_string());
    assert_eq!(run(cx, command_op("ping")).unwrap(), OpResult::Done);
    let marker = wait_for_file(cx, &opened.marker("command"));
    assert_eq!(
        serde_json::from_str::<Value>(&marker).unwrap(),
        json!({ "command": "ping" })
    );
    let instruct = super::ask_instruct(cx);
    assert_eq!(instruct, format!("Plugin {CONTRACT}:\ncontract instruct"));
}

#[gpui::test]
fn event_page_schedule_and_call_jobs_are_handled(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, true);
    let mut store = kg_store::Store::open(opened.data_dir.join("kagan.sqlite3")).unwrap();
    let persisted = store
        .append_events(&thread(), Timestamp(2), [EventKind::Idle])
        .unwrap();
    drop(store);
    emit_events(cx, persisted);
    let marker = wait_for_file(cx, &opened.marker("event"));
    let seen: Value = serde_json::from_str(&marker).unwrap();
    assert_eq!(seen["type"], "idle");
    assert_eq!(seen["threadId"], super::THREAD);
    assert_eq!(seen["projectId"], "prj_test");

    tool(cx, "runtime", Value::Null);
    let posted = Arc::new(Mutex::new(Vec::<Value>::new()));
    let heard = posted.clone();
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.on_event(move |event| {
            if let crate::HostUiEvent::PostPage { message, reply, .. } = event {
                if let Ok(value) = serde_json::from_str::<Value>(&message) {
                    heard.lock().unwrap().push(value);
                }
                let _ = reply.try_send(Ok(()));
            }
        });
    });
    let life = Arc::new(());
    let alive = Arc::downgrade(&life);
    cx.update(|cx| {
        crate::PluginHost::global(cx)
            .update(cx, |host, cx| {
                host.deliver_page(
                    &PluginId(CONTRACT.into()),
                    "board",
                    r#"{"from":"page"}"#,
                    alive,
                    cx,
                )
            })
            .unwrap();
    });
    let marker = wait_for_file(cx, &opened.marker("page"));
    let seen: Value = serde_json::from_str(&marker).unwrap();
    assert_eq!(seen["panelId"], "board");
    assert_eq!(seen["message"], json!({ "from": "page" }));
    for _ in 0..2000 {
        cx.run_until_parked();
        if !posted.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        posted.lock().unwrap().as_slice(),
        [json!({ "from": "contract", "echo": { "from": "page" } })]
    );

    cx.executor().advance_clock(Duration::from_mins(1));
    let marker = wait_for_file(cx, &opened.marker("schedule"));
    assert_eq!(
        serde_json::from_str::<Value>(&marker).unwrap(),
        json!({ "name": "tick" })
    );
    let called = super::answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "caller".into(),
            input: json!({ "word": "hi" }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = called else {
        panic!("not a tool reply");
    };
    assert!(!is_error, "{text}");
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({ "name": "echo", "input": { "word": "hi" }, "caller": CALLER })
    );
}

#[gpui::test]
fn a_runaway_loop_at_load_fails_and_the_plugin_loads_next_time(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let root = fixture.root.clone();
    let entry = root.join("entry.js");
    let original = std::fs::read_to_string(&entry).unwrap();
    std::fs::write(&entry, "for (;;) {}\n").unwrap();
    let _opened = open_contract(cx, fixture, false);
    let started = Instant::now();
    let first = raw_tool(cx, json!({ "probe": "runtime" }));
    let elapsed = started.elapsed();
    assert!(matches!(first, Err(OpError::Failed(_))), "{first:?}");
    assert!(
        elapsed >= Duration::from_secs(2),
        "load failed in {elapsed:?}, before the load budget could interrupt the loop"
    );
    std::fs::write(&entry, original).unwrap();
    let runtime = tool(cx, "runtime", Value::Null);
    assert_eq!(runtime["pluginId"], CONTRACT);
}

#[gpui::test]
fn a_runaway_loop_in_a_job_fails_and_the_host_serves_the_next_job(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let generic = run(cx, command_op("error")).unwrap_err();
    assert!(matches!(generic, OpError::Failed(_)), "{generic:?}");
    assert!(
        opened.marker("error-caught").is_file(),
        "the generic control error was not catchable in script"
    );
    let receive = dispatched(cx, command_op("loop"));
    let failed = settle_long(cx, &receive);
    assert!(matches!(failed, Err(OpError::Failed(_))), "{failed:?}");
    assert!(
        opened.marker("loop-started").is_file(),
        "the loop job never ran"
    );
    assert_budget_not_caught(cx, &opened, "loop-caught");
}

#[gpui::test]
fn a_spinning_plugin_is_stopped_without_holding_up_another_plugin(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let data = tempfile::tempdir().unwrap();
    let data_dir = dunce::canonicalize(data.path()).unwrap();
    let other = plugin_dir();
    open_kept(
        cx,
        &data_dir,
        data,
        &[installed_at(&fixture.root), installed_at(other.path())],
    );
    let started = Instant::now();
    let spinning = dispatched(cx, command_op("loop"));
    let reply = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "echo".into(),
            input: json!({ "text": "still here" }),
        }),
    )
    .unwrap();
    let OpResult::ToolReply { text, is_error } = reply else {
        panic!("not a tool reply");
    };
    assert!(!is_error, "{text}");
    assert_eq!(text, "dev.test.echo still here true");
    let failed = settle_long(cx, &spinning);
    assert!(matches!(failed, Err(OpError::Failed(_))), "{failed:?}");
    let error = failed.unwrap_err().to_string();
    assert!(
        error.contains(&format!(
            "plugin {CONTRACT} was unloaded before it answered loop"
        )),
        "{error}"
    );
    assert!(!super::plugin_loaded(cx, CONTRACT));
    assert!(
        super::status_error(cx, CONTRACT).is_some_and(|error| error.contains("ran too long")),
        "{:?}",
        super::status_error(cx, CONTRACT)
    );
    let marker = kg_core::plugin_data_dir(&data_dir, &PluginId(CONTRACT.into()))
        .join("markers/loop-started.json");
    assert!(marker.is_file(), "the spinning script never ran");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "a spinning plugin held up the host or another plugin for {:?}",
        started.elapsed()
    );
}

#[gpui::test]
fn a_runaway_loop_in_a_timer_fails_and_the_host_serves_the_next_job(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let opened = open_contract(cx, fixture, false);
    let receive = dispatched(cx, command_op("timer-loop"));
    let failed = settle_long(cx, &receive);
    assert!(matches!(failed, Err(OpError::Failed(_))), "{failed:?}");
    assert!(
        opened.marker("timer-started").is_file(),
        "the timer callback never ran"
    );
    assert_budget_not_caught(cx, &opened, "timer-caught");
}

#[gpui::test]
#[ignore = "wall-clock benchmark; run with --ignored"]
fn a_load_and_a_hundred_jobs_stay_within_the_budget(cx: &mut TestAppContext) {
    let fixture = materialize_free();
    let _opened = open_contract(cx, fixture, false);
    let started = Instant::now();
    tool(cx, "runtime", Value::Null);
    let load = started.elapsed();
    let started = Instant::now();
    for _ in 0..100 {
        assert_eq!(run(cx, command_op("ping")).unwrap(), OpResult::Done);
    }
    let jobs = started.elapsed();
    assert!(load < Duration::from_secs(5), "load took {load:?}");
    assert!(jobs < Duration::from_secs(1), "100 jobs took {jobs:?}");
}

#[test]
fn the_plugin_declarations_match_the_golden() {
    let dir = tempfile::tempdir().unwrap();
    crate::development::types(dir.path()).unwrap();
    let generated = std::fs::read_to_string(dir.path().join("kagan.d.ts")).unwrap();
    let golden = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/types/kagan.d.ts"),
    )
    .unwrap();
    assert_eq!(generated, golden);
}

#[test]
fn the_contract_fixture_manifest_is_internally_consistent() {
    let fixture = materialize_free();
    let manifest = read_manifest(&fixture.root).unwrap();
    assert_eq!(manifest.id.0, CONTRACT);
    assert!(manifest.exports.contains(&"echo".to_owned()));
    assert_eq!(manifest.schedules.len(), 1);
    assert_eq!(manifest.ui.panels.len(), 1);
    assert!(manifest.ui.panels[0].web.is_some());
}
