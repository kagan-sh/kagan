use std::path::PathBuf;
use std::time::{Duration, Instant};

use async_channel::bounded;
use futures::executor::block_on;
use kg_core::{
    ConfirmRole, EventSubscription, Runtime, Workspace, WorkspaceEvent, WorkspaceHandle,
    open_workspace, tokio_runtime,
};
use kg_domain::{Op, OpError, OpResult, ThreadId, WindowOp};

use super::{AppHost, Request, refuse_requests, serve_requests};
use crate::socket::v1::Host as _;

struct TestWorkspace {
    dir: tempfile::TempDir,
    handle: WorkspaceHandle,
    runtime: Runtime,
}

fn workspace() -> TestWorkspace {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let runtime = tokio_runtime();
    let handle = block_on(open_workspace(
        dir.path().join("data"),
        PathBuf::from("kg"),
        None,
        runtime.clone(),
    ))
    .unwrap_or_else(|error| panic!("{error}"));
    let workspace = TestWorkspace {
        dir,
        handle,
        runtime,
    };
    assert!(workspace.dir.path().exists());
    workspace
}

fn request(requests: &async_channel::Sender<Request>, request: Request) {
    requests
        .send_blocking(request)
        .unwrap_or_else(|error| panic!("{error}"));
}

struct QuitFixture {
    workspace: TestWorkspace,
    requests: async_channel::Sender<Request>,
    incoming: async_channel::Receiver<Request>,
    seen: async_channel::Receiver<WorkspaceEvent>,
    replied: async_channel::Receiver<Result<OpResult, OpError>>,
    _subscription: EventSubscription,
}

fn quit_fixture() -> QuitFixture {
    let workspace = workspace();
    let (requests, incoming) = async_channel::unbounded::<Request>();
    let (events, seen) = async_channel::unbounded::<WorkspaceEvent>();
    let subscription = workspace.handle.subscribe(move |event| {
        let _ = events.try_send(event.clone());
    });
    let (reply, replied) = bounded(1);
    request(
        &requests,
        Request::Dispatch {
            op: Box::new(Op::Window(WindowOp::Quit)),
            requester: None,
            reply,
        },
    );
    QuitFixture {
        workspace,
        requests,
        incoming,
        seen,
        replied,
        _subscription: subscription,
    }
}

#[test]
fn a_daemon_quit_answers_and_stops_before_dispatching() {
    let fixture = quit_fixture();
    serve_requests(
        &fixture.incoming,
        &fixture.workspace.handle,
        &fixture.workspace.runtime,
        true,
        None,
    );
    assert_eq!(block_on(fixture.replied.recv()), Ok(Ok(OpResult::Done)));
    assert!(
        fixture.seen.try_recv().is_err(),
        "the daemon answered quit without dispatching it to the workspace"
    );
}

#[test]
fn a_socket_quit_still_dispatches_to_the_workspace() {
    let QuitFixture {
        workspace,
        requests,
        incoming,
        seen,
        replied,
        _subscription,
    } = quit_fixture();
    let handle = workspace.handle.clone();
    let runtime = workspace.runtime.clone();
    let worker = std::thread::spawn(move || {
        serve_requests(&incoming, &handle, &runtime, false, None);
    });
    assert_eq!(block_on(replied.recv()), Ok(Ok(OpResult::Done)));
    let event = block_on(seen.recv()).unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(event, WorkspaceEvent::Window(WindowOp::Quit)));
    drop(requests);
    worker
        .join()
        .unwrap_or_else(|error| panic!("worker panicked: {error:?}"));
}

#[test]
fn refusing_startup_answers_errors_and_stops_on_quit() {
    let (requests, incoming) = async_channel::unbounded::<Request>();
    let (dispatch, dispatch_reply) = bounded(1);
    let (snapshot, snapshot_reply) = bounded(1);
    let (subscribe, subscribe_reply) = bounded(1);
    let (grid, grid_reply) = bounded(1);
    let (event_snapshot, event_snapshot_reply) = bounded(1);
    let (quit, quit_reply) = bounded(1);
    request(
        &requests,
        Request::Dispatch {
            op: Box::new(Op::Sidebar),
            requester: None,
            reply: dispatch,
        },
    );
    request(&requests, Request::Snapshot { reply: snapshot });
    request(
        &requests,
        Request::EventSnapshot {
            workspace: true,
            pending: false,
            reply: event_snapshot,
        },
    );
    request(&requests, Request::Subscribe { reply: subscribe });
    request(
        &requests,
        Request::Grid {
            thread_id: ThreadId("t1".into()),
            terminal: None,
            reply: grid,
        },
    );
    request(
        &requests,
        Request::Dispatch {
            op: Box::new(Op::Window(WindowOp::Quit)),
            requester: None,
            reply: quit,
        },
    );
    assert!(block_on(refuse_requests(
        incoming,
        OpError::Failed("cannot open".into())
    )));
    assert!(matches!(
        block_on(dispatch_reply.recv()),
        Ok(Err(OpError::Failed(_)))
    ));
    assert!(matches!(
        block_on(snapshot_reply.recv()),
        Ok(Err(OpError::Failed(_)))
    ));
    assert!(matches!(
        block_on(event_snapshot_reply.recv()),
        Ok(Err(OpError::Failed(_)))
    ));
    assert!(matches!(
        block_on(subscribe_reply.recv()),
        Ok(Err(OpError::Failed(_)))
    ));
    assert_eq!(block_on(grid_reply.recv()), Ok(None));
    assert_eq!(block_on(quit_reply.recv()), Ok(Ok(OpResult::Done)));
}

#[test]
fn snapshot_includes_standalone_approvals_and_answers_them() {
    let workspace = workspace();
    let (requests, incoming) = async_channel::unbounded::<Request>();
    let handle = workspace.handle.clone();
    let runtime = workspace.runtime.clone();
    let worker =
        std::thread::spawn(move || serve_requests(&incoming, &handle, &runtime, false, None));
    let host = AppHost {
        requests,
        host_id: "test-host".into(),
    };
    let asked_handle = workspace.handle.clone();
    let asked = std::thread::spawn(move || {
        block_on(asked_handle.ask_for_person_detail(
            None,
            None,
            "Install?".into(),
            None,
            Workspace::confirm_options("Install", ConfirmRole::Primary),
        ))
        .unwrap_or_else(|error| panic!("{error}"))
    });
    let until = Instant::now() + Duration::from_secs(5);
    let approval = loop {
        let snapshot = host.snapshot().unwrap_or_else(|error| panic!("{error}"));
        if let Some(pending) = snapshot.pending().into_iter().next() {
            break pending;
        }
        assert!(Instant::now() < until, "standalone approval did not appear");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(approval.title, "Install?");
    assert_eq!(approval.thread_id, ThreadId(String::new()));
    assert!(matches!(
        host.answer_standalone(approval.id, "approve".into()),
        Ok(OpResult::Done)
    ));
    assert_eq!(
        asked.join().unwrap_or_else(|error| panic!("{error:?}")),
        "approve"
    );
    let snapshot = host.snapshot().unwrap_or_else(|error| panic!("{error}"));
    assert!(snapshot.pending().is_empty());
    let events = host
        .snapshot_for(true, false)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(events.workspace.is_some());
    assert!(events.pending.is_none());
    drop(host);
    worker.join().unwrap_or_else(|error| panic!("{error:?}"));
}

#[cfg(unix)]
struct RealHost {
    workspace: TestWorkspace,
    name: std::ffi::OsString,
}

#[cfg(unix)]
fn real_socket_name(dir: &tempfile::TempDir) -> std::ffi::OsString {
    #[cfg(unix)]
    {
        let location =
            crate::socket::location_in(dir.path()).unwrap_or_else(|error| panic!("{error}"));
        crate::socket::name(&location)
            .unwrap_or_else(|error| panic!("{error}"))
            .to_os_string()
    }
    #[cfg(windows)]
    {
        let _ = dir;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or_default(|elapsed| elapsed.as_nanos());
        crate::socket::name(&std::ffi::OsString::from(format!(
            "kg-real-{}-{nanos}",
            std::process::id()
        )))
        .unwrap_or_else(|error| panic!("{error}"))
        .to_os_string()
    }
}

#[cfg(unix)]
fn real_host() -> RealHost {
    let workspace = workspace();
    let (requests, incoming) = async_channel::unbounded::<Request>();
    let handle = workspace.handle.clone();
    let runtime = workspace.runtime.clone();
    std::thread::spawn(move || serve_requests(&incoming, &handle, &runtime, false, None));
    let host: std::sync::Arc<dyn crate::socket::v1::Host> = std::sync::Arc::new(AppHost {
        requests,
        host_id: "test-host".into(),
    });
    let name = real_socket_name(&workspace.dir);
    let listener = crate::socket::bind(&name)
        .unwrap_or_else(|error| panic!("{error}"))
        .unwrap_or_else(|| panic!("socket already exists"));
    crate::socket::serve_host_with_auth(listener, std::sync::Arc::clone(&host), None);
    RealHost { workspace, name }
}

#[cfg(unix)]
struct WireClient {
    reader: std::io::BufReader<crate::local_socket::Stream>,
    writer: crate::local_socket::Stream,
}

#[cfg(unix)]
impl WireClient {
    fn connect(
        name: &std::ffi::OsStr,
        capabilities: kg_protocol::Capabilities,
    ) -> (Self, kg_protocol::ServerHello) {
        let writer =
            crate::local_socket::Stream::connect(name).unwrap_or_else(|error| panic!("{error}"));
        let reader = writer.try_clone().unwrap_or_else(|error| panic!("{error}"));
        let mut client = Self {
            reader: std::io::BufReader::new(reader),
            writer,
        };
        client.send(&kg_protocol::ClientHello {
            protocol: kg_protocol::PROTOCOL_VERSION,
            role: kg_protocol::ClientRole::Cli,
            token: None,
            client: "real-host-test".into(),
            capabilities,
        });
        let hello =
            kg_protocol::decode_line(&client.line()).unwrap_or_else(|error| panic!("{error}"));
        (client, hello)
    }

    fn send(&mut self, frame: &impl serde::Serialize) {
        use std::io::Write as _;
        let line = kg_protocol::encode_line(frame).unwrap_or_else(|error| panic!("{error}"));
        self.writer
            .write_all(line.as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
        self.writer
            .write_all(b"\n")
            .unwrap_or_else(|error| panic!("{error}"));
        self.writer
            .flush()
            .unwrap_or_else(|error| panic!("{error}"));
    }

    fn line(&mut self) -> String {
        use std::io::BufRead as _;
        let mut line = String::new();
        let read = self
            .reader
            .read_line(&mut line)
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(read > 0, "connection closed");
        line
    }

    fn frame(&mut self) -> kg_protocol::HostFrame {
        let line = self.line();
        kg_protocol::decode_line(&line)
            .unwrap_or_else(|error| panic!("bad frame {line:?}: {error}"))
    }
}

#[cfg(unix)]
fn call_workspace(handle: &WorkspaceHandle, op: Op) -> OpResult {
    block_on(async { handle.dispatch(op).await }).unwrap_or_else(|error| panic!("{error}"))
}

#[cfg(unix)]
fn real_project(workspace: &TestWorkspace, label: &str) -> kg_domain::ProjectId {
    let folder = workspace.dir.path().join(label);
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    let result = call_workspace(
        &workspace.handle,
        Op::Project(kg_domain::ProjectOp::Add { path: folder }),
    );
    let OpResult::Project(project) = result else {
        panic!("expected a project, got {result:?}");
    };
    project.id
}

#[cfg(unix)]
fn real_script(workspace: &TestWorkspace, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let path = workspace.dir.path().join(name);
    std::fs::write(&path, body).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    path.display().to_string()
}

#[cfg(unix)]
fn real_run(
    workspace: &TestWorkspace,
    project_id: kg_domain::ProjectId,
    program: String,
    title: &str,
) -> kg_domain::ThreadId {
    let result = call_workspace(
        &workspace.handle,
        Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
            project_id,
            program,
            link: kg_domain::Link::Terminal,
            title: Some(title.into()),
            environment: kg_domain::EnvironmentSpec::ProjectDefault,
            metadata: None,
            prompt_file: None,
            prompt: None,
            options: Vec::new(),
            lifecycle_owner_thread_id: None,
            quiet: false,
            parent_thread_id: None,
            visibility: None,
        }))),
    );
    let OpResult::Thread(thread) = result else {
        panic!("expected a thread, got {result:?}");
    };
    thread.id
}

#[cfg(unix)]
#[test]
fn real_host_replays_missed_thread_events_after_since_seq() {
    let host = real_host();
    let project = real_project(&host.workspace, "replay-project");
    let program = real_script(&host.workspace, "replay.sh", "#!/bin/sh\nexec cat\n");
    let thread_id = real_run(&host.workspace, project, program, "Replay");
    let (mut first, _) = WireClient::connect(&host.name, kg_protocol::Capabilities::default());
    first.send(&kg_protocol::ClientFrame::Subscribe {
        topics: vec![kg_protocol::Topic::ThreadEvents {
            thread_id: thread_id.clone(),
        }],
        since_seq: None,
    });
    let kg_protocol::HostFrame::Snapshot { .. } = first.frame() else {
        panic!("expected a snapshot");
    };
    let _ = call_workspace(
        &host.workspace.handle,
        Op::Thread(kg_domain::ThreadOp::Send {
            id: thread_id.clone(),
            text: Some("seen\n".into()),
            file: None,
        }),
    );
    let kg_protocol::HostFrame::Event(kg_protocol::HostEvent::ThreadEvent { event, .. }) =
        first.frame()
    else {
        panic!("expected the live thread event");
    };
    let last_seq = event.seq;
    drop(first);
    for text in ["missed-one\n", "missed-two\n", "missed-three\n"] {
        let _ = call_workspace(
            &host.workspace.handle,
            Op::Thread(kg_domain::ThreadOp::Send {
                id: thread_id.clone(),
                text: Some(text.into()),
                file: None,
            }),
        );
    }
    let OpResult::Events(expected) = call_workspace(
        &host.workspace.handle,
        Op::Thread(kg_domain::ThreadOp::Events {
            id: thread_id.clone(),
            after_seq: Some(last_seq),
            before_seq: None,
            limit: None,
            order: Some(kg_domain::Order::Asc),
            kind: None,
            all: true,
        }),
    ) else {
        panic!("expected events");
    };
    assert!(expected.len() >= 3, "missed events: {expected:?}");
    assert_eq!(expected[0].seq, last_seq + 1);
    for pair in expected.windows(2) {
        assert_eq!(pair[1].seq, pair[0].seq + 1, "event log has a gap");
    }
    let (mut second, _) = WireClient::connect(&host.name, kg_protocol::Capabilities::default());
    second.send(&kg_protocol::ClientFrame::Subscribe {
        topics: vec![kg_protocol::Topic::ThreadEvents {
            thread_id: thread_id.clone(),
        }],
        since_seq: Some(last_seq),
    });
    let kg_protocol::HostFrame::Snapshot { .. } = second.frame() else {
        panic!("expected a snapshot");
    };
    let mut replayed = Vec::new();
    while replayed.len() < expected.len() {
        let kg_protocol::HostFrame::Event(kg_protocol::HostEvent::ThreadEvent {
            thread_id: seen_thread,
            event,
        }) = second.frame()
        else {
            panic!("expected a replayed thread event");
        };
        assert_eq!(seen_thread, thread_id);
        replayed.push(*event);
    }
    for (seen, want) in replayed.iter().zip(&expected) {
        assert_eq!(seen, want);
    }
    host.workspace.handle.end_programs();
}

#[cfg(unix)]
#[test]
fn real_host_writer_side_grid_diff_keeps_row_zero_for_a_slow_client() {
    let host = real_host();
    let project = real_project(&host.workspace, "grid-project");
    let long = "x".repeat(180);
    let body = format!(
        "#!/bin/sh\n\
         sleep 0.6\n\
         i=0\n\
         while [ $i -lt 50 ]; do\n\
           j=2\n\
           while [ $j -le 60 ]; do\n\
             printf '\\033[%d;1Hframe %02d row %02d {long}' \"$j\" \"$i\" \"$j\"\n\
             j=$((j+1))\n\
           done\n\
           sleep 0.04\n\
           i=$((i+1))\n\
         done\n\
         printf '\\033[1;1HROW0-KEPT'\n\
         sleep 0.08\n\
         i=0\n\
         while [ $i -lt 10 ]; do\n\
           j=2\n\
           while [ $j -le 60 ]; do\n\
             printf '\\033[%d;1Hafter %02d row %02d {long}' \"$j\" \"$i\" \"$j\"\n\
             j=$((j+1))\n\
           done\n\
           sleep 0.04\n\
           i=$((i+1))\n\
         done\n\
         printf '\\033[6;1HROW5-FINAL'\n\
         sleep 30\n"
    );
    let program = real_script(&host.workspace, "grid.sh", &body);
    let thread_id = real_run(&host.workspace, project, program, "Grid");
    let _ = call_workspace(
        &host.workspace.handle,
        Op::Thread(kg_domain::ThreadOp::Resize {
            id: thread_id.clone(),
            terminal: None,
            cols: 240,
            rows: 60,
        }),
    );
    let (mut client, _) = WireClient::connect(
        &host.name,
        kg_protocol::Capabilities {
            compact_grid: true,
            ..kg_protocol::Capabilities::default()
        },
    );
    client.send(&kg_protocol::ClientFrame::Subscribe {
        topics: vec![kg_protocol::Topic::TerminalScreen {
            thread_id: thread_id.clone(),
        }],
        since_seq: None,
    });
    let kg_protocol::HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected a snapshot");
    };
    let until = Instant::now() + Duration::from_secs(12);
    let final_version = loop {
        let settled = host
            .workspace
            .handle
            .read(|workspace, _| {
                workspace.grid(&thread_id, None).and_then(|grid| {
                    let row = grid.lines.get(5)?;
                    let text: String = row.iter().map(|cell| cell.c).collect();
                    text.contains("ROW5-FINAL").then_some(grid.version)
                })
            })
            .unwrap_or_else(|error| panic!("{error}"));
        if let Some(version) = settled {
            break version;
        }
        assert!(
            Instant::now() < until,
            "the slow grid never reached its final row"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let until = Instant::now() + Duration::from_secs(15);
    let mut applied = kg_protocol::CompactGrid::default();
    while applied.meta.version < final_version {
        assert!(
            Instant::now() < until,
            "grid updates never reached version {final_version}"
        );
        let kg_protocol::HostFrame::Event(kg_protocol::HostEvent::GridUpdate(update)) =
            client.frame()
        else {
            panic!("expected a grid update");
        };
        assert_eq!(update.thread_id.as_ref(), Some(&thread_id));
        applied.apply(&update);
    }
    let row0: String = applied.rows.first().map_or_else(String::new, |row| {
        row.spans.iter().map(|span| span.text.as_str()).collect()
    });
    assert!(row0.contains("ROW0-KEPT"), "row zero was lost: {row0:?}");
    host.workspace.handle.end_programs();
}

struct ApprovalHost {
    workspace: TestWorkspace,
    auth: std::sync::Arc<crate::socket::v1::HostAuth>,
    key: kg_protocol::SigningKeypair,
    handshake_hash: [u8; 32],
    stream: Option<kg_protocol::NoiseStream<std::net::TcpStream>>,
}

fn approval_host() -> ApprovalHost {
    let workspace = workspace();
    let (requests, incoming) = async_channel::unbounded::<Request>();
    let handle = workspace.handle.clone();
    let runtime = workspace.runtime.clone();
    std::thread::spawn(move || serve_requests(&incoming, &handle, &runtime, false, None));
    let auth_dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let auth = std::sync::Arc::new(
        crate::socket::v1::HostAuth::load_or_create(auth_dir.path().to_path_buf())
            .unwrap_or_else(|error| panic!("{error}")),
    );
    let host: std::sync::Arc<dyn crate::socket::v1::Host> = std::sync::Arc::new(AppHost {
        requests,
        host_id: auth.host_id().to_string(),
    });
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|error| panic!("{error}"));
    crate::socket::host_listener::serve_with_auth(
        listener,
        std::sync::Arc::clone(&host),
        std::sync::Arc::clone(&auth),
    );
    let challenge = auth
        .start_pairing("phone")
        .unwrap_or_else(|error| panic!("{error}"));
    let (_device, token) = auth
        .confirm_pairing(&challenge.code)
        .unwrap_or_else(|error| panic!("{error}"));
    let seed: [u8; 32] = kg_domain::hex::decode(&token).unwrap().try_into().unwrap();
    let key = kg_protocol::SigningKeypair::from_seed(seed);
    let (stream, handshake_hash) =
        connect_paired_ui(address, &key, &auth.identity().verifying_key());
    ApprovalHost {
        workspace,
        auth,
        key,
        handshake_hash,
        stream: Some(stream),
    }
}

fn connect_paired_ui(
    address: std::net::SocketAddr,
    key: &kg_protocol::SigningKeypair,
    host_key: &kg_protocol::VerifyingPubkey,
) -> (kg_protocol::NoiseStream<std::net::TcpStream>, [u8; 32]) {
    let stream = std::net::TcpStream::connect(address).unwrap_or_else(|error| panic!("{error}"));
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut stream = kg_protocol::NoiseStream::connect_ik(stream, key, host_key)
        .unwrap_or_else(|error| panic!("{error}"));
    let handshake_hash = stream.handshake_hash();
    stream
        .write_frame_line(&kg_protocol::ClientHello {
            protocol: kg_protocol::PROTOCOL_VERSION,
            role: kg_protocol::ClientRole::Ui,
            token: None,
            client: "real-host-test".into(),
            capabilities: kg_protocol::Capabilities::default(),
        })
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let _: kg_protocol::ServerHello =
        kg_protocol::decode_line(&line).unwrap_or_else(|error| panic!("{error}"));
    (stream, handshake_hash)
}

struct PairedClient {
    stream: kg_protocol::NoiseStream<std::net::TcpStream>,
}

impl ApprovalHost {
    fn take_client(&mut self) -> PairedClient {
        PairedClient {
            stream: self.stream.take().expect("paired client stream"),
        }
    }
}

impl PairedClient {
    fn reply(&mut self, frame: &kg_protocol::ClientFrame) -> Result<Box<OpResult>, OpError> {
        self.stream.write_frame_line(frame).unwrap();
        let line = self.stream.read_frame_line().unwrap().unwrap();
        let kg_protocol::HostFrame::Reply { result, .. } =
            kg_protocol::decode_line(&line).unwrap_or_else(|error| panic!("{error}"))
        else {
            panic!("expected a reply");
        };
        result.into()
    }
}

fn approval_receipt(
    host: &ApprovalHost,
    approval: &kg_domain::PendingInteraction,
    option: &str,
    prompt: &str,
    fields: &std::collections::BTreeMap<String, serde_json::Value>,
) -> kg_protocol::ApprovalReceipt {
    let digests = kg_protocol::approval_digests(prompt, fields);
    let mut receipt = kg_protocol::ApprovalReceipt {
        host_id: host.auth.host_id(),
        handshake_hash: host.handshake_hash,
        interaction_id: approval.id.0.clone(),
        prompt_digest: digests.prompt_digest,
        option_id: option.into(),
        fields_digest: digests.fields_digest,
        device_id: host.key.verifying_key().device_id(),
        signature: String::new(),
    };
    receipt.sign(&host.key);
    receipt
}

fn answer_frame(
    approval: &kg_domain::PendingInteraction,
    fields: &std::collections::BTreeMap<String, serde_json::Value>,
    receipt: kg_protocol::ApprovalReceipt,
) -> kg_protocol::ClientFrame {
    kg_protocol::ClientFrame::PersonAnswer {
        id: 1,
        target: kg_protocol::AnswerTarget::Standalone {
            interaction_id: approval.id.clone(),
        },
        option_id: "approve".into(),
        fields: fields.clone(),
        receipt: Some(receipt),
    }
}

fn assert_approval_rejected(
    host: &ApprovalHost,
    result: &Result<Box<OpResult>, OpError>,
    needle: &str,
) {
    assert!(
        matches!(result, Err(OpError::Invalid(message)) if message.contains("approval receipt") && message.contains(needle)),
        "{result:?}"
    );
    let pending = host
        .workspace
        .handle
        .read(|workspace, _| workspace.standalone_pending_approvals().len())
        .unwrap();
    assert_eq!(pending, 1);
}

#[test]
fn real_host_rejects_tampered_approval_fields_and_prompt() {
    let mut host = approval_host();
    let asked_handle = host.workspace.handle.clone();
    let asked = std::thread::spawn(move || {
        block_on(asked_handle.ask_for_person_detail(
            None,
            None,
            "Deploy the build?".into(),
            None,
            Workspace::confirm_options("Deploy", ConfirmRole::Primary),
        ))
        .unwrap_or_else(|error| panic!("{error}"))
    });
    let until = Instant::now() + Duration::from_secs(5);
    let approval = loop {
        let approvals = host
            .workspace
            .handle
            .read(|workspace, _| workspace.standalone_pending_approvals())
            .unwrap_or_else(|error| panic!("{error}"));
        if let Some(approval) = approvals.into_iter().next() {
            break approval;
        }
        assert!(Instant::now() < until, "standalone approval did not appear");
        std::thread::sleep(Duration::from_millis(10));
    };
    let fields =
        std::collections::BTreeMap::from([("answer".to_string(), serde_json::json!("yes"))]);
    let mut tampered = fields.clone();
    tampered.insert("answer".into(), serde_json::json!("no"));
    let mut client = host.take_client();
    let receipt = approval_receipt(&host, &approval, "approve", "Deploy the build?", &fields);
    assert_approval_rejected(
        &host,
        &client.reply(&answer_frame(&approval, &tampered, receipt)),
        "fields",
    );
    let receipt = approval_receipt(&host, &approval, "approve", "A different prompt", &fields);
    assert_approval_rejected(
        &host,
        &client.reply(&answer_frame(&approval, &fields, receipt)),
        "prompt",
    );
    let receipt = approval_receipt(&host, &approval, "approve", "Deploy the build?", &fields);
    assert_eq!(
        client.reply(&answer_frame(&approval, &fields, receipt)),
        Ok(Box::new(OpResult::Done))
    );
    assert_eq!(asked.join().unwrap(), "approve");
    assert!(
        host.workspace
            .handle
            .read(|workspace, _| workspace.standalone_pending_approvals().is_empty())
            .unwrap()
    );
    host.workspace.handle.end_programs();
}
