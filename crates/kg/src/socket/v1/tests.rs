use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read as _, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use kg_core::{CoreEvent, CoreEventBus, CoreEventSubscription, WorkspaceEvent, WorkspaceSnapshot};
use kg_domain::{
    Op, OpError, OpResult, PendingInteraction, PendingInteractionId, PreferenceChanged, Project,
    ProjectId, ProjectKind, QueuedMessage, ThreadId, ThreadOp, ThreadRuntime, Timestamp, UpdateOp,
    WindowOp,
};
use kg_protocol::{
    AnswerTarget, ApprovalReceipt, Capabilities, ClientFrame, ClientHello, ClientRole, DeviceScope,
    Domain, GridSnapshot, HostEvent, HostFrame, HostId, NoiseHandshake, NoiseStream,
    NotificationEvent, PROTOCOL_VERSION, ServerHello, SigningKeypair, Topic, approval_digests,
    decode_line, encode_line, redeem_payload, setup_prompt,
};

use super::*;
use crate::local_socket::Stream;
use crate::socket::host_listener::{
    Advertise, Listen, bind_loopback, serve_loopback_with_auth, serve_loopback_with_auth_timeout,
    serve_with_auth, start_with_auth_advertise,
};
use crate::socket::pairing::PairedDevice;

fn test_name(label: &str) -> (tempfile::TempDir, OsString) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("kg-v1-{label}-"))
        .tempdir()
        .unwrap();
    #[cfg(unix)]
    let name = crate::socket::name(&crate::socket::location_in(dir.path()).unwrap())
        .unwrap()
        .to_os_string();
    #[cfg(windows)]
    let name = {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or_default(|elapsed| elapsed.as_nanos());
        crate::socket::name(&OsString::from(format!(
            "kg-v1-{label}-{}-{nanos}",
            std::process::id(),
        )))
        .unwrap()
        .to_os_string()
    };
    (dir, name)
}

fn write_line(writer: &mut impl Write, line: &str) {
    writer.write_all(line.as_bytes()).unwrap();
    writer.write_all(b"\n").unwrap();
    writer.flush().unwrap();
}

fn write_frame(writer: &mut impl Write, frame: &impl serde::Serialize) {
    write_line(writer, &encode_line(frame).unwrap());
}

fn read_line(reader: &mut impl BufRead) -> String {
    let mut line = String::new();
    let read = reader.read_line(&mut line).unwrap();
    assert!(read > 0, "connection closed");
    line
}

fn read_frame(reader: &mut impl BufRead) -> HostFrame {
    let line = read_line(reader);
    kg_protocol::decode_line(&line).unwrap_or_else(|error| panic!("bad frame {line:?}: {error}"))
}

fn spawn_server(name: &OsStr, host: Arc<dyn Host>, auth: Option<Arc<HostAuth>>) {
    let listener = crate::socket::bind(name).unwrap().unwrap();
    crate::socket::serve_host_with_auth(listener, host, auth);
}

fn workspace_client(
    name: &OsStr,
    host: Arc<dyn Host>,
    auth: Option<Arc<HostAuth>>,
    dir: &tempfile::TempDir,
) -> TestClient {
    spawn_server(name, host, auth);
    let caps = Capabilities {
        workspace_deltas: true,
        compact_grid: false,
    };
    let (mut client, _) =
        TestClient::hello_with(name, ClientRole::Cli, Some(host_token(dir)), caps);
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Workspace],
        since_seq: None,
    });
    client
}

struct TestClient {
    reader: BufReader<Stream>,
    writer: Stream,
}

impl TestClient {
    fn hello(name: &OsStr, role: ClientRole, token: Option<String>) -> (Self, ServerHello) {
        Self::hello_with(name, role, token, Capabilities::default())
    }

    fn hello_with(
        name: &OsStr,
        role: ClientRole,
        token: Option<String>,
        capabilities: Capabilities,
    ) -> (Self, ServerHello) {
        let writer = Stream::connect(name).unwrap();
        let reader = writer.try_clone().unwrap();
        let mut client = Self {
            reader: BufReader::new(reader),
            writer,
        };
        write_frame(
            &mut client.writer,
            &ClientHello {
                protocol: PROTOCOL_VERSION,
                role,
                token,
                client: "kg-test".into(),
                capabilities,
            },
        );
        let line = read_line(&mut client.reader);
        let hello: ServerHello = if let Ok(hello) = kg_protocol::decode_line(&line) {
            hello
        } else {
            let error: OpError = kg_protocol::decode_line(&line).unwrap();
            panic!("handshake refused: {error:?}");
        };
        (client, hello)
    }

    fn send(&mut self, frame: &ClientFrame) {
        write_frame(&mut self.writer, frame);
    }

    fn send_json(&mut self, line: &str) {
        write_line(&mut self.writer, line);
    }

    fn frame(&mut self) -> HostFrame {
        read_frame(&mut self.reader)
    }

    fn raw(&mut self) -> serde_json::Value {
        serde_json::from_str(&read_line(&mut self.reader)).unwrap()
    }

    fn reply(&mut self, id: u64) -> Result<Box<OpResult>, OpError> {
        let HostFrame::Reply { id: seen, result } = self.frame() else {
            panic!("expected a reply");
        };
        assert_eq!(seen, id);
        result.into()
    }
}

struct AuthHost {
    bus: CoreEventBus,
    snapshot: Mutex<Arc<WorkspaceSnapshot>>,
    runtimes: Mutex<BTreeMap<ThreadId, ThreadRuntime>>,
    queued: Mutex<BTreeMap<ThreadId, Vec<QueuedMessage>>>,
    pending: Mutex<Vec<PendingInteraction>>,
    answers: Mutex<Vec<String>>,
    terminal: Mutex<Vec<Option<u32>>>,
    barrier: Option<Arc<Barrier>>,
    snapshot_barrier: Mutex<Option<Arc<Barrier>>>,
    dispatch_threads: Mutex<Vec<Option<String>>>,
    snapshot_for: Mutex<Vec<(bool, bool)>>,
    replay: Mutex<Vec<kg_domain::Event>>,
    replay_delay: Mutex<Option<Duration>>,
    subscribe_entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    subscribe_release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl AuthHost {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            bus: CoreEventBus::new(16),
            snapshot: Mutex::new(Arc::new(WorkspaceSnapshot {
                generation: 1,
                projects: vec![Project {
                    id: ProjectId("p1".into()),
                    kind: ProjectKind::Standard,
                    name: "p1".into(),
                    path: std::path::PathBuf::from("/tmp/p1"),
                    git_remote_url: None,
                    sort: 0,
                    program: None,
                }],
                environments: Vec::new(),
                threads: Vec::new(),
                sections: Vec::new(),
                saved_programs: Vec::new(),
            })),
            runtimes: Mutex::new(BTreeMap::new()),
            queued: Mutex::new(BTreeMap::new()),
            pending: Mutex::new(vec![sample_approval()]),
            answers: Mutex::new(Vec::new()),
            terminal: Mutex::new(Vec::new()),
            barrier: None,
            snapshot_barrier: Mutex::new(None),
            dispatch_threads: Mutex::new(Vec::new()),
            snapshot_for: Mutex::new(Vec::new()),
            replay: Mutex::new(Vec::new()),
            replay_delay: Mutex::new(None),
            subscribe_entered: Mutex::new(None),
            subscribe_release: Mutex::new(None),
        })
    }

    fn with_subscribe_gate(
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> Arc<Self> {
        let host = Self::new();
        let mut host = Arc::try_unwrap(host).unwrap_or_else(|_| panic!("unique host"));
        host.subscribe_entered = Mutex::new(Some(entered));
        host.subscribe_release = Mutex::new(Some(release));
        Arc::new(host)
    }

    fn with_barrier(barrier: Arc<Barrier>) -> Arc<Self> {
        let host = Self::new();
        let mut host = Arc::try_unwrap(host).unwrap_or_else(|_| panic!("unique host"));
        host.barrier = Some(barrier);
        Arc::new(host)
    }

    fn with_snapshot_barrier(barrier: Arc<Barrier>) -> Arc<Self> {
        let host = Self::new();
        let mut host = Arc::try_unwrap(host).unwrap_or_else(|_| panic!("unique host"));
        host.snapshot_barrier = Mutex::new(Some(barrier));
        Arc::new(host)
    }

    fn pending_for(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &PendingInteractionId,
    ) -> Option<PendingInteraction> {
        let pending = kg_process::lock(&self.pending);
        pending
            .iter()
            .find(|interaction| {
                &interaction.id == interaction_id
                    && match thread_id {
                        Some(thread_id) => &interaction.thread_id == thread_id,
                        None => interaction.thread_id.0.is_empty(),
                    }
            })
            .cloned()
    }
}

fn sample_approval() -> PendingInteraction {
    PendingInteraction {
        id: PendingInteractionId("appr_1".into()),
        thread_id: ThreadId(String::new()),
        title: "Install?".into(),
        options: kg_core::Workspace::confirm_options("Install", kg_core::ConfirmRole::Primary),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    }
}

impl Host for AuthHost {
    fn hello(&self) -> ServerHello {
        let capabilities = Vec::new();
        let version = "test-version".to_owned();
        let host_id = "test-host".to_owned();
        ServerHello {
            capabilities,
            version,
            host_id,
            protocol: PROTOCOL_VERSION,
            scope: None,
        }
    }

    fn snapshot(&self) -> Result<HostSnapshot, OpError> {
        let pending = kg_process::lock(&self.pending).clone();
        let mut pending_interactions = Vec::new();
        let mut standalone_approvals = Vec::new();
        for interaction in pending {
            if interaction.thread_id.0.is_empty() {
                standalone_approvals.push(interaction);
            } else {
                pending_interactions.push(interaction);
            }
        }
        let workspace = Arc::clone(&kg_process::lock(&self.snapshot));
        Ok(HostSnapshot {
            sections: workspace.sections.clone(),
            saved_programs: workspace.saved_programs.clone(),
            workspace,
            thread_runtimes: kg_process::lock(&self.runtimes).clone(),
            queued: kg_process::lock(&self.queued).clone(),
            pending_interactions,
            standalone_approvals,
        })
    }

    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<EventSnapshot, OpError> {
        if let Some(barrier) = kg_process::lock(&self.snapshot_barrier).take() {
            barrier.wait();
            barrier.wait();
        }
        kg_process::lock(&self.snapshot_for).push((workspace, pending));
        Ok(self.snapshot()?.into_event(workspace, pending))
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        let entered = kg_process::lock(&self.subscribe_entered).take();
        let release = kg_process::lock(&self.subscribe_release).take();
        if let Some(entered) = entered {
            let _ = entered.send(());
        }
        if let Some(release) = release {
            let _ = release.recv();
        }
        Ok(self.bus.subscribe())
    }

    fn interaction_title(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &PendingInteractionId,
    ) -> Result<Option<String>, OpError> {
        Ok(self
            .pending_for(thread_id, interaction_id)
            .map(|interaction| interaction.title))
    }

    fn interaction_detail(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &PendingInteractionId,
    ) -> Result<Option<kg_domain::ApprovalDetail>, OpError> {
        Ok(self
            .pending_for(thread_id, interaction_id)
            .and_then(|interaction| interaction.detail))
    }

    fn replay_events(
        &self,
        thread_id: &ThreadId,
        after: u64,
    ) -> Result<Vec<kg_domain::Event>, OpError> {
        if let Some(delay) = *kg_process::lock(&self.replay_delay) {
            thread::sleep(delay);
        }
        Ok(kg_process::lock(&self.replay)
            .iter()
            .filter(|event| &event.thread_id == thread_id && event.seq > after)
            .cloned()
            .collect())
    }

    fn notification(&self, event: &WorkspaceEvent) -> Result<Option<NotificationEvent>, OpError> {
        let notification = match event {
            WorkspaceEvent::Notice(thread_id, _) => Some(NotificationEvent {
                thread_id: thread_id.clone(),
                kind: "notice".into(),
                title: "Notice".into(),
                body: String::new(),
                at: Timestamp(7),
            }),
            WorkspaceEvent::Queue(thread_id) => Some(NotificationEvent {
                thread_id: thread_id.clone(),
                kind: "queue".into(),
                title: "Queue".into(),
                body: String::new(),
                at: Timestamp(7),
            }),
            WorkspaceEvent::AutomationPaused(name, reason) => Some(NotificationEvent {
                thread_id: ThreadId(String::new()),
                kind: "automation_paused".into(),
                title: name.clone(),
                body: reason.clone(),
                at: Timestamp(7),
            }),
            _ => None,
        };
        Ok(notification)
    }

    fn dispatch(
        &self,
        _op: Op,
        _gone: &Receiver<()>,
        _waiting: &mut dyn FnMut(&str),
        _remote: bool,
    ) -> Result<OpResult, OpError> {
        kg_process::lock(&self.dispatch_threads).push(thread::current().name().map(str::to_owned));
        if let Some(barrier) = &self.barrier {
            barrier.wait();
        }
        Ok(OpResult::Done)
    }

    fn grid(&self, _thread_id: &ThreadId) -> Option<GridSnapshot> {
        Some(GridSnapshot::default())
    }

    fn grid_terminal(&self, _thread_id: &ThreadId, terminal: Option<u32>) -> Option<GridSnapshot> {
        kg_process::lock(&self.terminal).push(terminal);
        Some(GridSnapshot::default())
    }

    fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        _fields: BTreeMap<String, serde_json::Value>,
    ) -> Result<OpResult, OpError> {
        kg_process::lock(&self.answers).push(format!(
            "thread:{thread_id}:{}:{option_id}",
            interaction_id.0
        ));
        Ok(OpResult::Done)
    }

    fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
    ) -> Result<OpResult, OpError> {
        kg_process::lock(&self.answers)
            .push(format!("standalone:{}:{option_id}", interaction_id.0));
        Ok(OpResult::Done)
    }

    fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
    ) -> Result<OpResult, OpError> {
        kg_process::lock(&self.answers).push(format!("cancel:{thread_id}:{}", interaction_id.0));
        Ok(OpResult::Done)
    }

    fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: String,
        run: bool,
    ) -> Result<OpResult, OpError> {
        kg_process::lock(&self.answers).push(format!("setup:{}:{hash}:{run}", project_id.0));
        Ok(OpResult::Done)
    }
}

fn auth_dir() -> (tempfile::TempDir, Arc<HostAuth>) {
    let dir = tempfile::tempdir().unwrap();
    let auth = Arc::new(HostAuth::load_or_create(dir.path().to_path_buf()).unwrap());
    (dir, auth)
}

fn live_remote_host(
    host: &Arc<AuthHost>,
    auth: &Arc<HostAuth>,
) -> (crate::remote_host::LiveRemoteHost, SocketAddr) {
    let handle = crate::socket::host_listener::start_stoppable(
        Listen::Port(0),
        Arc::clone(host) as Arc<dyn Host>,
        Arc::clone(auth),
        None,
    )
    .unwrap();
    let addr = handle.addr();
    let control = crate::remote_host::LiveRemoteHost::new(
        Arc::clone(host) as Arc<dyn Host>,
        Arc::clone(auth),
        Some(handle),
    );
    (control, addr)
}

fn host_token(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join("host.token"))
        .unwrap()
        .trim()
        .to_owned()
}

fn parse_text_reply(frame: HostFrame) -> serde_json::Value {
    let HostFrame::Reply { result, .. } = frame else {
        panic!("expected a reply");
    };
    let Ok(boxed) = Result::<Box<OpResult>, OpError>::from(result) else {
        panic!("expected text result");
    };
    let OpResult::Text(text) = *boxed else {
        panic!("expected text result");
    };
    serde_json::from_str(&text).unwrap()
}

fn set_generation(host: &AuthHost, generation: u64) {
    let mut snapshot = kg_process::lock(&host.snapshot);
    let mut updated = (**snapshot).clone();
    updated.generation = generation;
    *snapshot = Arc::new(updated);
}

#[test]
fn cli_and_host_token_sessions_reject_ui_and_person_answers() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("cli-refuse");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut cli, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    cli.send(&ClientFrame::PersonAnswer {
        id: 1,
        target: AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("appr_1".into()),
        },
        option_id: "approve".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(
        matches!(cli.reply(1), Err(OpError::Invalid(message)) if message.contains("person approvals"))
    );
    cli.send(&ClientFrame::CancelQuestion {
        id: 2,
        thread_id: ThreadId("t1".into()),
        interaction_id: PendingInteractionId("appr_1".into()),
        receipt: None,
    });
    assert!(matches!(cli.reply(2), Err(OpError::Invalid(_))));
    assert!(kg_process::lock(&host.answers).is_empty());

    assert_ui_refused(&name, Some(host_token(&dir)));
}

#[test]
fn local_socket_without_auth_refuses_ui_and_person_answers() {
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("local-refuse");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, None);
    assert_ui_refused(&name, Some("any-token".into()));
    assert_ui_refused(&name, None);
    let (mut cli, _) = TestClient::hello(&name, ClientRole::Cli, None);
    cli.send(&ClientFrame::PersonAnswer {
        id: 11,
        target: AnswerTarget::Thread {
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("int_1".into()),
        },
        option_id: "decline".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(matches!(cli.reply(11), Err(OpError::Invalid(message)) if message == WINDOW_ONLY));
    cli.send(&ClientFrame::PairStart {
        id: 12,
        label: "phone".into(),
        advertise: None,
        auto_confirm: false,
    });
    assert!(matches!(cli.reply(12), Err(OpError::Invalid(message)) if message == WINDOW_ONLY));
    assert!(kg_process::lock(&host.answers).is_empty());
}

#[test]
fn workspace_updates_carry_only_changed_runtimes_and_queued_rows() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("workspace-runtime");
    let mut client = workspace_client(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
        &dir,
    );
    let HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected the initial snapshot");
    };
    let thread = ThreadId("t1".into());
    kg_process::lock(&host.runtimes).insert(
        thread.clone(),
        ThreadRuntime {
            busy: true,
            extras: vec![2],
            ..ThreadRuntime::default()
        },
    );
    kg_process::lock(&host.queued).insert(
        thread.clone(),
        vec![QueuedMessage {
            id: 1,
            text: "waiting".into(),
            attachments: Vec::new(),
            origin: None,
        }],
    );
    set_generation(&host, 2);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 2 })
    );
    let HostFrame::Event(HostEvent::WorkspaceDelta(delta)) = client.frame() else {
        panic!("expected a workspace delta");
    };
    assert!(delta.upserted_projects.is_empty());
    assert!(delta.upserted_threads.is_empty());
    assert!(delta.upserted_thread_runtimes[&thread].busy);
    assert_eq!(delta.upserted_thread_runtimes[&thread].extras, vec![2]);
    assert_eq!(delta.upserted_queued[&thread].len(), 1);

    kg_process::lock(&host.queued).remove(&thread);
    set_generation(&host, 3);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 3 })
    );
    let HostFrame::Event(HostEvent::WorkspaceDelta(delta)) = client.frame() else {
        panic!("expected a workspace delta");
    };
    assert!(delta.upserted_queued.is_empty());
    assert_eq!(delta.removed_queued, vec![thread]);
}

#[test]
fn workspace_generation_jump_emits_resync_before_the_full_workspace() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("resync");
    let mut client = workspace_client(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
        &dir,
    );
    let HostFrame::Snapshot { generation: 1, .. } = client.frame() else {
        panic!("expected the initial snapshot");
    };
    set_generation(&host, 9);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 9 })
    );
    assert_eq!(
        client.frame(),
        HostFrame::Event(HostEvent::Resync { generation: 9 })
    );
    assert!(matches!(
        client.frame(),
        HostFrame::Event(HostEvent::WorkspaceChanged { generation: 9, .. })
    ));
}

#[test]
fn screen_dirty_main_and_extra_terminal_are_both_delivered() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("screen-dirty");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    let thread_id = ThreadId("t1".into());
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::TerminalScreen {
            thread_id: thread_id.clone(),
        }],
        since_seq: None,
    });
    client.send(&ClientFrame::Ping { seq: 1 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 1 });
    assert!(host.bus.publish(CoreEvent::ScreenDirty {
        thread_id: thread_id.clone(),
        extra: None,
    }));
    assert!(host.bus.publish(CoreEvent::ScreenDirty {
        thread_id,
        extra: Some(2),
    }));
    let mut terminals = Vec::new();
    for _ in 0..2 {
        let frame = client.raw();
        assert_eq!(frame["type"], "event");
        assert_eq!(frame["payload"]["type"], "screen_dirty");
        terminals.push(
            frame["payload"]
                .get("terminal")
                .and_then(serde_json::Value::as_u64),
        );
    }
    terminals.sort_unstable();
    assert_eq!(terminals, vec![None, Some(2)]);
}

fn assert_ui_refused(name: &OsStr, token: Option<String>) {
    let mut writer = Stream::connect(name).unwrap();
    let mut reader = BufReader::new(writer.try_clone().unwrap());
    write_frame(
        &mut writer,
        &ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token,
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        },
    );
    let error: OpError = kg_protocol::decode_line(&read_line(&mut reader)).unwrap();
    assert!(matches!(error, OpError::Invalid(_)));
    assert_eq!(reader.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn workspace_changed_sends_workspace_without_pending_when_not_subscribed() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("workspace-only");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut cli, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    cli.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Workspace],
        since_seq: None,
    });
    let HostFrame::Snapshot { .. } = cli.frame() else {
        panic!("expected a snapshot");
    };
    kg_process::lock(&host.snapshot_for).clear();
    set_generation(&host, 2);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 2 })
    );
    let HostFrame::Event(HostEvent::WorkspaceChanged { generation, .. }) = cli.frame() else {
        panic!("expected a workspace change");
    };
    assert_eq!(generation, 2);
    assert_eq!(*kg_process::lock(&host.snapshot_for), vec![(true, false)]);

    kg_process::lock(&host.snapshot_for).clear();
    cli.send(&ClientFrame::Unsubscribe {
        topics: vec![Topic::Workspace],
    });
    cli.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Interactions],
        since_seq: None,
    });
    cli.send(&ClientFrame::Ping { seq: 1 });
    assert_eq!(cli.frame(), HostFrame::Pong { seq: 1 });
    kg_process::lock(&host.snapshot_for).clear();
    kg_process::lock(&host.pending).push(sample_approval());
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 3 })
    );
    let HostFrame::Event(HostEvent::PendingChanged { pending }) = cli.frame() else {
        panic!("expected pending change");
    };
    assert_eq!(pending.len(), 2);
    assert_eq!(*kg_process::lock(&host.snapshot_for), vec![(false, true)]);
}

#[test]
fn lagged_interactions_only_subscriber_receives_fresh_pending() {
    let (dir, auth) = auth_dir();
    let barrier = Arc::new(Barrier::new(2));
    let host = AuthHost::with_snapshot_barrier(Arc::clone(&barrier));
    let (_socket_dir, name) = test_name("lagged-interactions");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Interactions],
        since_seq: None,
    });
    client.send(&ClientFrame::Ping { seq: 1 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 1 });

    set_generation(&host, 2);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 2 })
    );
    barrier.wait();
    let mut second = sample_approval();
    second.id = PendingInteractionId("appr_2".into());
    kg_process::lock(&host.pending).push(second);
    for generation in 3..40 {
        set_generation(&host, generation);
        assert!(host.bus.publish(CoreEvent::WorkspaceChanged { generation }));
    }
    barrier.wait();

    let mut saw_lagged = false;
    loop {
        match client.frame() {
            HostFrame::Event(HostEvent::Lagged { .. }) => saw_lagged = true,
            HostFrame::Event(HostEvent::PendingChanged { pending }) if saw_lagged => {
                assert_eq!(pending.len(), 2);
                break;
            }
            HostFrame::Event(HostEvent::PendingChanged { .. }) => {}
            other => panic!("unexpected frame {other:?}"),
        }
    }
}

#[test]
fn workspace_bursts_are_coalesced_without_disconnecting() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("coalesce");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Workspace, Topic::Interactions],
        since_seq: None,
    });
    let HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected a snapshot");
    };
    for generation in 2..=40 {
        set_generation(&host, generation);
        assert!(host.bus.publish(CoreEvent::WorkspaceChanged { generation }));
    }
    loop {
        match client.frame() {
            HostFrame::Snapshot { generation: 40, .. }
            | HostFrame::Event(HostEvent::WorkspaceChanged { generation: 40, .. }) => break,
            HostFrame::Snapshot { .. }
            | HostFrame::Event(
                HostEvent::PendingChanged { .. }
                | HostEvent::WorkspaceChanged { .. }
                | HostEvent::Resync { .. }
                | HostEvent::Lagged { .. },
            ) => {}
            other => panic!("unexpected frame {other:?}"),
        }
    }
}

#[test]
fn grid_terminal_extra_is_forwarded_and_spawn_jobs_run_on_tokio() {
    let barrier = Arc::new(Barrier::new(3));
    let host = AuthHost::with_barrier(Arc::clone(&barrier));
    let (dir, auth) = auth_dir();
    let (_socket_dir, name) = test_name("grid-tokio");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    let grid = encode_line(&ClientFrame::Grid {
        id: 1,
        thread_id: ThreadId("t1".into()),
        terminal: None,
    })
    .unwrap();
    let grid = grid.replacen("\"thread_id\"", "\"terminal\":2,\"thread_id\"", 1);
    client.send_json(&grid);
    let HostFrame::Grid { id, grid } = client.frame() else {
        panic!("expected grid");
    };
    assert_eq!(id, 1);
    assert_eq!(grid, Some(GridSnapshot::default()));
    assert_eq!(
        kg_process::lock(&host.terminal).last().copied(),
        Some(Some(2))
    );

    client.send(&ClientFrame::Dispatch {
        id: 2,
        op: Box::new(Op::Sidebar),
    });
    client.send(&ClientFrame::Dispatch {
        id: 3,
        op: Box::new(Op::Sidebar),
    });
    barrier.wait();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let HostFrame::Reply { id, result } = client.frame() else {
            panic!("expected reply");
        };
        assert!(matches!(result.into(), Ok(result) if *result == OpResult::Done));
        ids.push(id);
    }
    ids.sort_unstable();
    assert_eq!(ids, vec![2, 3]);
    for name in kg_process::lock(&host.dispatch_threads).iter().flatten() {
        assert_ne!(name, "kg-socket-v1-job");
    }
}

#[test]
fn notifications_and_shared_preferences_are_mirrored_to_subscribed_sessions() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("push");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Notifications, Topic::Preferences],
        since_seq: None,
    });
    client.send(&ClientFrame::Ping { seq: 1 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 1 });
    let thread_id = ThreadId("t1".into());
    assert!(
        host.bus
            .publish(CoreEvent::Workspace(WorkspaceEvent::Notice(
                thread_id.clone(),
                kg_domain::NotifyReason::Asked,
            )))
    );
    let notification = client.raw();
    assert_eq!(notification["type"], "event");
    assert_eq!(notification["payload"]["type"], "notification");
    assert_eq!(notification["payload"]["thread_id"], "t1");
    assert_eq!(notification["payload"]["kind"], "notice");
    assert_eq!(notification["payload"]["title"], "Notice");

    assert!(host.bus.publish(CoreEvent::Workspace(WorkspaceEvent::Queue(
        thread_id.clone(),
    ))));
    let queue = client.raw();
    assert_eq!(queue["payload"]["type"], "notification");
    assert_eq!(queue["payload"]["kind"], "queue");

    assert!(
        host.bus
            .publish(CoreEvent::Workspace(WorkspaceEvent::AutomationPaused(
                "nightly".into(),
                "3 failed".into()
            )))
    );
    let paused = client.raw();
    assert_eq!(paused["payload"]["type"], "notification");
    assert_eq!(paused["payload"]["kind"], "automation_paused");
    assert_eq!(paused["payload"]["title"], "nightly");
    assert_eq!(paused["payload"]["body"], "3 failed");

    assert!(
        host.bus
            .publish(CoreEvent::PreferenceChanged(PreferenceChanged {
                key: "density".into(),
                value: serde_json::json!("compact"),
            }))
    );
    assert!(
        host.bus
            .publish(CoreEvent::PreferenceChanged(PreferenceChanged {
                key: "notify".into(),
                value: serde_json::json!("asks"),
            }))
    );
    let preference = client.raw();
    assert_eq!(preference["type"], "event");
    assert_eq!(preference["payload"]["type"], "preference_changed");
    assert_eq!(preference["payload"]["key"], "notify");
    assert_eq!(preference["payload"]["value"], "asks");
}

#[test]
fn unsubscribed_cli_callers_receive_no_push_events() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("no-push");
    spawn_server(&name, Arc::clone(&host) as Arc<dyn Host>, Some(auth));
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    assert!(
        host.bus
            .publish(CoreEvent::Workspace(WorkspaceEvent::Notice(
                ThreadId("t1".into()),
                kg_domain::NotifyReason::Asked,
            )))
    );
    assert!(
        host.bus
            .publish(CoreEvent::PreferenceChanged(PreferenceChanged {
                key: "notify".into(),
                value: serde_json::json!("asks"),
            }))
    );
    client.send(&ClientFrame::Dispatch {
        id: 1,
        op: Box::new(Op::Sidebar),
    });
    let HostFrame::Reply { id, .. } = client.frame() else {
        panic!("cli received an unsolicited push frame");
    };
    assert_eq!(id, 1);
}

fn pair_viewer_for_test(auth: &HostAuth, label: &str) -> (SigningKeypair, PairedDevice) {
    let challenge = auth.start_pairing(label).unwrap();
    let key = SigningKeypair::generate();
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload(&[5; 32], &challenge.ticket, &device_id, label);
    let signature = kg_domain::hex::encode(&key.sign(Domain::PairRedeem, &payload));
    let device = auth
        .redeem_pairing(
            &challenge.ticket,
            &device_id.to_string(),
            label,
            &[5; 32],
            &signature,
        )
        .unwrap();
    (key, device)
}

fn pair_for_test(auth: &HostAuth, label: &str) -> (SigningKeypair, PairedDevice) {
    let challenge = auth.start_pairing(label).unwrap();
    let key = SigningKeypair::generate();
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload(&[4; 32], &challenge.ticket, &device_id, label);
    let signature = kg_domain::hex::encode(&key.sign(Domain::PairRedeem, &payload));
    auth.redeem_pairing(
        &challenge.ticket,
        &device_id.to_string(),
        label,
        &[4; 32],
        &signature,
    )
    .unwrap();
    let device = auth.confirm_pending(&challenge.code).unwrap();
    (key, device)
}

fn loopback_server(host: Arc<dyn Host>, auth: Arc<HostAuth>) -> SocketAddr {
    let listener = bind_loopback(0).unwrap();
    let addr = listener.local_addr().unwrap();
    serve_loopback_with_auth(listener, host, auth);
    addr
}

fn loopback_server_timeout(
    host: Arc<dyn Host>,
    auth: Arc<HostAuth>,
    timeout: Duration,
) -> SocketAddr {
    let listener = bind_loopback(0).unwrap();
    let addr = listener.local_addr().unwrap();
    serve_loopback_with_auth_timeout(listener, host, auth, timeout);
    addr
}

fn noise_ik(
    addr: SocketAddr,
    key: &SigningKeypair,
    host_key: &kg_protocol::VerifyingPubkey,
) -> NoiseStream<TcpStream> {
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    NoiseStream::connect_ik(stream, key, host_key).unwrap()
}

fn redeeming_frame(
    id: u64,
    ticket: &str,
    key: &SigningKeypair,
    hash: &[u8; 32],
    label: &str,
) -> ClientFrame {
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload(hash, ticket, &device_id, label);
    let signature = kg_domain::hex::encode(&key.sign(Domain::PairRedeem, &payload));
    ClientFrame::PairRedeem {
        id,
        ticket: ticket.to_owned(),
        device_id: device_id.to_string(),
        label: label.to_owned(),
        signature,
    }
}

fn send_ui_hello(stream: &mut NoiseStream<TcpStream>) -> String {
    stream
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token: None,
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    stream.read_frame_line().unwrap().unwrap()
}

fn paired_ui(
    addr: SocketAddr,
    auth: &HostAuth,
    key: &SigningKeypair,
) -> (NoiseStream<TcpStream>, ServerHello, [u8; 32]) {
    let mut stream = noise_ik(addr, key, &auth.identity().verifying_key());
    let hash = stream.handshake_hash();
    let line = send_ui_hello(&mut stream);
    let hello: ServerHello = decode_line(&line).unwrap();
    (stream, hello, hash)
}

#[derive(Clone, Copy)]
struct ReceiptSpec<'a> {
    action: &'a str,
    thread_id: &'a str,
    interaction_id: &'a str,
    option_id: &'a str,
    prompt: &'a str,
    fields: &'a BTreeMap<String, serde_json::Value>,
}

fn receipt_with(
    key: &SigningKeypair,
    host_id: HostId,
    hash: [u8; 32],
    spec: ReceiptSpec<'_>,
) -> ApprovalReceipt {
    let digests = approval_digests(spec.prompt, spec.fields);
    let mut receipt = ApprovalReceipt {
        host_id,
        handshake_hash: hash,
        interaction_id: spec.interaction_id.to_owned(),
        action: spec.action.to_owned(),
        thread_id: spec.thread_id.to_owned(),
        prompt_digest: digests.prompt_digest,
        option_id: spec.option_id.to_owned(),
        fields_digest: digests.fields_digest,
        detail_digest: kg_protocol::detail_digest(None),
        device_id: key.verifying_key().device_id(),
        signature: String::new(),
    };
    receipt.sign(key);
    receipt
}

fn receipt_for(
    key: &SigningKeypair,
    host_id: HostId,
    hash: [u8; 32],
    interaction_id: &str,
    option_id: &str,
) -> ApprovalReceipt {
    receipt_with(
        key,
        host_id,
        hash,
        ReceiptSpec {
            action: "answer",
            thread_id: "",
            interaction_id,
            option_id,
            prompt: "Install?",
            fields: &BTreeMap::new(),
        },
    )
}

fn setup_receipt_for(
    key: &SigningKeypair,
    host_id: HostId,
    hash: [u8; 32],
    interaction_id: &str,
    option_id: &str,
) -> ApprovalReceipt {
    let project = ProjectId("p1".into());
    let prompt = setup_prompt(&project, "abc");
    receipt_with(
        key,
        host_id,
        hash,
        ReceiptSpec {
            action: "setup",
            thread_id: "",
            interaction_id,
            option_id,
            prompt: &prompt,
            fields: &BTreeMap::new(),
        },
    )
}

#[test]
fn pair_redeem_over_noise_ik_redeems_once_and_burns_after_five_failures() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let key = SigningKeypair::from_seed([21; 32]);
    let host_key = auth.identity().verifying_key();
    let challenge = auth.start_pairing("phone").unwrap();
    let mut stream = noise_ik(addr, &key, &host_key);
    let hash = stream.handshake_hash();
    stream
        .write_frame_line(&redeeming_frame(7, &challenge.ticket, &key, &hash, "phone"))
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let HostFrame::PairRedeemed {
        id,
        host_id,
        device_id,
        scope,
    } = decode_line(&line).unwrap()
    else {
        panic!("expected pair redeemed");
    };
    assert_eq!(id, 7);
    assert_eq!(host_id, auth.host_id().to_string());
    assert_eq!(device_id, key.verifying_key().device_id().to_string());
    assert_eq!(scope, DeviceScope::Viewer);
    assert_eq!(
        stream.read_frame_line().unwrap(),
        None,
        "the host closes after one pairing attempt"
    );
    let confirmed = auth.confirm_pending(&challenge.code).unwrap();
    assert_eq!(confirmed.id.to_string(), device_id);
    assert_eq!(confirmed.scope, DeviceScope::Operator);
    assert!(auth.is_device_active(&confirmed.id));
    let mut retry = noise_ik(addr, &key, &host_key);
    let retry_hash = retry.handshake_hash();
    retry
        .write_frame_line(&redeeming_frame(
            8,
            &challenge.ticket,
            &key,
            &retry_hash,
            "phone",
        ))
        .unwrap();
    let line = retry.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(message)) if message.contains("expired")));
    drop(retry);

    let second = auth.start_pairing("tablet").unwrap();
    for attempt in 0..super::super::pairing::MAX_PAIRING_ATTEMPTS {
        let mut stream = noise_ik(addr, &key, &host_key);
        let hash = stream.handshake_hash();
        let mut frame = redeeming_frame(
            u64::from(attempt) + 1,
            &second.ticket,
            &key,
            &hash,
            "tablet",
        );
        if let ClientFrame::PairRedeem { signature, .. } = &mut frame {
            *signature = "00".repeat(64);
        }
        stream.write_frame_line(&frame).unwrap();
        let line = stream.read_frame_line().unwrap().unwrap();
        let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
            panic!("expected a refusal");
        };
        let result: Result<Box<OpResult>, OpError> = result.into();
        assert!(matches!(result, Err(OpError::Invalid(_))));
        assert_eq!(stream.read_frame_line().unwrap(), None);
    }
    let mut stream = noise_ik(addr, &key, &host_key);
    let hash = stream.handshake_hash();
    stream
        .write_frame_line(&redeeming_frame(99, &second.ticket, &key, &hash, "tablet"))
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a refusal");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(message)) if message.contains("expired")));
    drop(dir);
}

#[test]
fn tampering_with_the_paired_store_does_not_grant_auth() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (valid_key, device) = pair_for_test(&auth, "phone");
    let attacker = SigningKeypair::from_seed([77; 32]);
    let attacker_id = attacker.verifying_key().device_id();
    assert!(!auth.is_device_active(&attacker_id));
    let path = dir.path().join("paired_devices.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["devices"][0]["id"] = serde_json::json!(attacker_id.to_string());
    raw["devices"][0]["pubkey"] =
        serde_json::json!(kg_domain::hex::encode(attacker.verifying_key().as_bytes()));
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    assert!(!auth.is_device_active(&attacker_id));
    assert!(auth.is_device_active(&device.id));
    let mut stream = noise_ik(addr, &attacker, &auth.identity().verifying_key());
    let line = send_ui_hello(&mut stream);
    let error: OpError = decode_line(&line).unwrap();
    assert!(matches!(error, OpError::Invalid(_)));
    assert!(HostAuth::load_or_create(dir.path().to_path_buf()).is_err());
    let (mut valid, hello, _) = paired_ui(addr, &auth, &valid_key);
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    assert_eq!(device.id, valid_key.verifying_key().device_id());
    valid
        .write_frame_line(&ClientFrame::Ping { seq: 5 })
        .unwrap();
    let line = valid.read_frame_line().unwrap().unwrap();
    assert_eq!(
        decode_line::<HostFrame>(&line).unwrap(),
        HostFrame::Pong { seq: 5 }
    );
}

#[test]
fn pair_revoke_disconnects_a_live_paired_session() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, device) = pair_for_test(&auth, "phone");
    let (mut paired, _, _) = paired_ui(addr, &auth, &key);
    let (_socket_dir, name) = test_name("revoke-live");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut ui, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    ui.send(&ClientFrame::PairRevoke {
        id: 4,
        device_id: device.id.to_string(),
    });
    let reply = parse_text_reply(ui.frame());
    assert_eq!(reply["revoked"], true);
    assert_eq!(paired.read_frame_line().unwrap(), None);
    assert!(!auth.is_device_active(&device.id));
    drop(dir);
}

#[test]
fn preauth_noise_message_over_the_limit_is_rejected_before_accumulating() {
    let client_key = SigningKeypair::from_seed([61; 32]);
    let server_key = SigningKeypair::from_seed([62; 32]);
    let mut client = NoiseHandshake::connect_ik(&client_key, &server_key.verifying_key()).unwrap();
    let mut server = NoiseHandshake::accept_ik(&server_key).unwrap();
    let first = client.write_message().unwrap();
    server.read_message(&first).unwrap();
    let second = server.write_message().unwrap();
    client.read_message(&second).unwrap();
    let (_, mut writer) = client.into_session().unwrap().split();
    let session = server.into_session().unwrap();
    let wire = writer.encrypt_message(&vec![0u8; 70_000]).unwrap();
    let first_len = usize::from(u16::from_be_bytes([wire[0], wire[1]])) + 2;
    let first_frame = wire[..first_len].to_vec();
    let (mut client_stream, server_stream) = tokio::io::duplex(256 * 1024);
    let mut transport = super::transport::Transport::noise(server_stream, session);
    futures::executor::block_on(async move {
        use tokio::io::AsyncWriteExt as _;
        client_stream.write_all(&first_frame).await.unwrap();
        drop(client_stream);
        let mut frames = kg_protocol::FrameReader::new(kg_protocol::MAX_PREAUTH_FRAME_BYTES);
        let error = transport.incoming.read_line(&mut frames).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    });
}

#[test]
fn preauth_oversized_frames_and_idle_slowloris_are_dropped() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server_timeout(
        Arc::clone(&host) as Arc<dyn Host>,
        Arc::clone(&auth),
        Duration::from_millis(50),
    );
    let key = SigningKeypair::from_seed([31; 32]);
    let mut stream = noise_ik(addr, &key, &auth.identity().verifying_key());
    let big = ClientHello {
        protocol: PROTOCOL_VERSION,
        role: ClientRole::Cli,
        token: None,
        client: "x".repeat(5000),
        capabilities: Capabilities::default(),
    };
    stream.write_frame_line(&big).unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let error: OpError = decode_line(&line).unwrap();
    assert!(matches!(error, OpError::Invalid(_)));
    assert!(stream.read_frame_line().unwrap().is_none());

    let mut idle = TcpStream::connect(addr).unwrap();
    idle.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let started = Instant::now();
    let mut byte = [0_u8; 1];
    let read = idle.read(&mut byte);
    assert!(matches!(read, Ok(0) | Err(_)));
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(20), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    drop(dir);
}

#[test]
fn preauth_one_byte_slowloris_times_out() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server_timeout(
        Arc::clone(&host) as Arc<dyn Host>,
        Arc::clone(&auth),
        Duration::from_millis(50),
    );
    let mut stalled = TcpStream::connect(addr).unwrap();
    stalled.write_all(&[0]).unwrap();
    stalled.flush().unwrap();
    stalled
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let started = Instant::now();
    let mut byte = [0_u8; 1];
    let read = stalled.read(&mut byte);
    assert!(matches!(read, Ok(0) | Err(_)));
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(20), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    drop(dir);
}

#[test]
fn loopback_rejects_public_device_id_and_pubkey_tokens() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (_key, device) = pair_for_test(&auth, "phone");
    let attacker = SigningKeypair::from_seed([78; 32]);
    let pubkey = kg_domain::hex::encode(device.pubkey.as_bytes());
    for bad in [device.id.to_string(), pubkey] {
        let mut stream = noise_ik(addr, &attacker, &auth.identity().verifying_key());
        stream
            .write_frame_line(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Cli,
                token: Some(bad),
                client: "kg-test".into(),
                capabilities: Capabilities::default(),
            })
            .unwrap();
        let line = stream.read_frame_line().unwrap().unwrap();
        let error: OpError = decode_line(&line).unwrap();
        assert!(matches!(error, OpError::Invalid(_)), "{error:?}");
        assert!(stream.read_frame_line().unwrap().is_none());
    }
    drop(dir);
}

#[test]
fn approval_receipts_are_verified_against_the_paired_session() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let valid = receipt_for(&key, host_id, hash, "appr_1", "approve");
    paired
        .write_frame_line(&ClientFrame::PersonAnswer {
            id: 1,
            target: AnswerTarget::Standalone {
                interaction_id: PendingInteractionId("appr_1".into()),
            },
            option_id: "approve".into(),
            fields: BTreeMap::new(),
            receipt: Some(valid.clone()),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { id, result } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    assert_eq!(id, 1);
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert_eq!(result, Ok(Box::new(OpResult::Done)));

    let mut tampered = valid.clone();
    tampered.option_id.push('!');
    paired
        .write_frame_line(&ClientFrame::PersonAnswer {
            id: 2,
            target: AnswerTarget::Standalone {
                interaction_id: PendingInteractionId("appr_1".into()),
            },
            option_id: "decline".into(),
            fields: BTreeMap::new(),
            receipt: Some(tampered),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("approval receipt"))
    );

    let wrong_hash = receipt_for(&key, host_id, [0; 32], "appr_1", "decline");
    paired
        .write_frame_line(&ClientFrame::PersonAnswer {
            id: 3,
            target: AnswerTarget::Standalone {
                interaction_id: PendingInteractionId("appr_1".into()),
            },
            option_id: "decline".into(),
            fields: BTreeMap::new(),
            receipt: Some(wrong_hash),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(message)) if message.contains("handshake")));
    assert_eq!(
        *kg_process::lock(&host.answers),
        vec!["standalone:appr_1:approve"]
    );
    drop(dir);
}

#[test]
fn approval_receipts_cover_setup_approvals() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let setup_receipt = setup_receipt_for(&key, host_id, hash, "setup:p1:abc", "approve");
    paired
        .write_frame_line(&ClientFrame::ApproveSetup {
            id: 4,
            project_id: ProjectId("p1".into()),
            hash: "abc".into(),
            run: true,
            receipt: Some(setup_receipt),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
    let replay = setup_receipt_for(&key, host_id, hash, "setup:p1:abc", "approve");
    let result = send_and_reply(
        &mut paired,
        &setup_approval(6, "p1", "abc", true, Some(replay)),
    );
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("already used")),
        "{result:?}"
    );
    let mut bad_setup = setup_receipt_for(&key, host_id, hash, "setup:p1:abc", "approve");
    bad_setup.signature.push('0');
    paired
        .write_frame_line(&ClientFrame::ApproveSetup {
            id: 5,
            project_id: ProjectId("p1".into()),
            hash: "abc".into(),
            run: true,
            receipt: Some(bad_setup),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a reply");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(_))));
    assert_eq!(*kg_process::lock(&host.answers), vec!["setup:p1:abc:true"]);
    drop(dir);
}

fn flip_hex_case(signature: &str) -> String {
    let mut chars: Vec<char> = signature.chars().collect();
    if let Some(index) = chars.iter().position(char::is_ascii_alphabetic) {
        chars[index] = if chars[index].is_ascii_lowercase() {
            chars[index].to_ascii_uppercase()
        } else {
            chars[index].to_ascii_lowercase()
        };
    }
    chars.into_iter().collect()
}

#[test]
fn setup_receipt_replay_with_flipped_hex_case_is_rejected() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let receipt = setup_receipt_for(&key, host_id, hash, "setup:p1:abc", "approve");
    let result = send_and_reply(
        &mut paired,
        &setup_approval(1, "p1", "abc", true, Some(receipt.clone())),
    );
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
    let mut flipped = receipt;
    flipped.signature = flip_hex_case(&flipped.signature);
    let result = send_and_reply(
        &mut paired,
        &setup_approval(2, "p1", "abc", true, Some(flipped)),
    );
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("already used")),
        "{result:?}"
    );
    drop(dir);
}

#[test]
fn setup_receipt_for_a_missing_project_is_not_claimed() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let missing = ProjectId("missing".into());
    let prompt = setup_prompt(&missing, "abc");
    let fields = BTreeMap::new();
    let receipt = receipt_with(
        &key,
        host_id,
        hash,
        ReceiptSpec {
            action: "setup",
            thread_id: "",
            interaction_id: "setup:missing:abc",
            option_id: "approve",
            prompt: &prompt,
            fields: &fields,
        },
    );
    let result = send_and_reply(
        &mut paired,
        &setup_approval(3, "missing", "abc", true, Some(receipt.clone())),
    );
    assert!(matches!(&result, Err(OpError::NotFound(_))), "{result:?}");
    let mut projects = kg_process::lock(&host.snapshot).projects.clone();
    projects.push(Project {
        id: ProjectId("missing".into()),
        kind: ProjectKind::Standard,
        name: "missing".into(),
        path: std::path::PathBuf::from("/tmp/missing"),
        git_remote_url: None,
        sort: 0,
        program: None,
    });
    let current = Arc::clone(&kg_process::lock(&host.snapshot));
    *kg_process::lock(&host.snapshot) = Arc::new(WorkspaceSnapshot {
        projects,
        ..(*current).clone()
    });
    let result = send_and_reply(
        &mut paired,
        &setup_approval(4, "missing", "abc", true, Some(receipt)),
    );
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
    drop(dir);
}

fn send_and_reply(
    stream: &mut NoiseStream<TcpStream>,
    frame: &ClientFrame,
) -> Result<Box<OpResult>, OpError> {
    stream.write_frame_line(frame).unwrap();
    let HostFrame::Reply { result, .. } =
        decode_line(&stream.read_frame_line().unwrap().unwrap()).unwrap()
    else {
        panic!("expected a reply");
    };
    result.into()
}

fn standalone_answer(
    id: u64,
    interaction_id: &str,
    option_id: &str,
    receipt: Option<ApprovalReceipt>,
) -> ClientFrame {
    ClientFrame::PersonAnswer {
        id,
        target: AnswerTarget::Standalone {
            interaction_id: PendingInteractionId(interaction_id.into()),
        },
        option_id: option_id.into(),
        fields: BTreeMap::new(),
        receipt,
    }
}

fn setup_approval(
    id: u64,
    project_id: &str,
    hash: &str,
    run: bool,
    receipt: Option<ApprovalReceipt>,
) -> ClientFrame {
    ClientFrame::ApproveSetup {
        id,
        project_id: ProjectId(project_id.into()),
        hash: hash.into(),
        run,
        receipt,
    }
}

#[test]
fn approval_receipts_cannot_be_replayed_or_omitted_for_person_answers() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let declined = receipt_for(&key, host_id, hash, "appr_1", "decline");
    for (id, interaction, option) in [(1, "appr_2", "decline"), (2, "appr_1", "approve")] {
        let result = send_and_reply(
            &mut paired,
            &standalone_answer(id, interaction, option, Some(declined.clone())),
        );
        assert!(
            matches!(&result, Err(OpError::Invalid(message)) if message.contains("approval receipt")),
            "{result:?}"
        );
    }
    let result = send_and_reply(
        &mut paired,
        &standalone_answer(3, "appr_1", "decline", Some(declined)),
    );
    assert_eq!(result, Ok(Box::new(OpResult::Done)));

    let result = send_and_reply(
        &mut paired,
        &standalone_answer(4, "appr_1", "approve", None),
    );
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("requires an approval receipt")),
        "{result:?}"
    );
    assert_eq!(
        *kg_process::lock(&host.answers),
        vec!["standalone:appr_1:decline"]
    );
    drop(dir);
}

#[test]
fn approval_receipts_cannot_be_replayed_or_omitted_for_setup_approvals() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let setup = setup_receipt_for(&key, host_id, hash, "setup:p1:abc", "approve");
    for (id, project, setup_hash, run) in [
        (5, "p2", "abc", true),
        (6, "p1", "def", true),
        (7, "p1", "abc", false),
    ] {
        let result = send_and_reply(
            &mut paired,
            &setup_approval(id, project, setup_hash, run, Some(setup.clone())),
        );
        assert!(
            matches!(&result, Err(OpError::Invalid(message)) if message.contains("approval receipt")),
            "{result:?}"
        );
    }
    let result = send_and_reply(&mut paired, &setup_approval(8, "p1", "abc", true, None));
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("requires an approval receipt")),
        "{result:?}"
    );
    assert!(kg_process::lock(&host.answers).is_empty());
    drop(dir);
}

#[test]
fn ping_pong_and_capability_events_are_pushed() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("caps");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let caps = Capabilities {
        workspace_deltas: true,
        compact_grid: true,
    };
    let (mut client, _) =
        TestClient::hello_with(&name, ClientRole::Cli, Some(host_token(&dir)), caps);
    client.send(&ClientFrame::Ping { seq: 44 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 44 });
    let thread_id = ThreadId("t1".into());
    client.send(&ClientFrame::Subscribe {
        topics: vec![
            Topic::Workspace,
            Topic::TerminalScreen {
                thread_id: thread_id.clone(),
            },
        ],
        since_seq: None,
    });
    let HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected a snapshot");
    };
    set_generation(&host, 2);
    assert!(
        host.bus
            .publish(CoreEvent::WorkspaceChanged { generation: 2 })
    );
    let HostFrame::Event(HostEvent::WorkspaceDelta(delta)) = client.frame() else {
        panic!("expected a workspace delta");
    };
    assert_eq!(delta.generation, 2);
    assert!(host.bus.publish(CoreEvent::ScreenDirty {
        thread_id,
        extra: Some(2),
    }));
    let HostFrame::Event(HostEvent::GridUpdate(update)) = client.frame() else {
        panic!("expected a grid update");
    };
    assert_eq!(update.terminal, Some(2));
    assert_eq!(
        kg_process::lock(&host.terminal).last().copied(),
        Some(Some(2))
    );
}

fn remote_server(host: Arc<dyn Host>, auth: Arc<HostAuth>) -> SocketAddr {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let addr = listener.local_addr().unwrap();
    serve_with_auth(listener, host, auth);
    SocketAddr::from(([127, 0, 0, 1], addr.port()))
}

#[test]
fn non_loopback_listener_requires_noise_ik_with_a_paired_device() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = remote_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let token = host_token(&dir);
    let key = SigningKeypair::from_seed([51; 32]);
    let host_key = auth.identity().verifying_key();

    let mut token_only = noise_ik(addr, &key, &host_key);
    token_only
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some(token),
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let line = token_only.read_frame_line().unwrap().unwrap();
    let error: OpError = decode_line(&line).unwrap();
    assert!(matches!(error, OpError::Invalid(_)), "{error:?}");
    assert!(token_only.read_frame_line().unwrap().is_none());

    let (paired_key, _) = pair_for_test(&auth, "remote");
    let mut paired = noise_ik(addr, &paired_key, &host_key);
    paired
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: None,
            client: "kg-test".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    let hello: ServerHello = decode_line(&line).unwrap();
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    paired
        .write_frame_line(&ClientFrame::Ping { seq: 9 })
        .unwrap();
    let line = paired.read_frame_line().unwrap().unwrap();
    assert_eq!(
        decode_line::<HostFrame>(&line).unwrap(),
        HostFrame::Pong { seq: 9 }
    );

    let mut plaintext = TcpStream::connect(addr).unwrap();
    plaintext
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    plaintext.write_all(b"{\"type\":\"hello\"}\n").unwrap();
    plaintext.shutdown(std::net::Shutdown::Write).unwrap();
    let mut byte = [0u8; 1];
    let read = plaintext.read(&mut byte);
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    drop(dir);
}

#[test]
fn cancel_question_requires_a_scoped_receipt_over_a_paired_session() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut paired, _, hash) = paired_ui(addr, &auth, &key);
    let host_id = auth.host_id();
    let thread_id = ThreadId("t1".into());
    let interaction_id = PendingInteractionId("int_1".into());
    kg_process::lock(&host.pending).push(PendingInteraction {
        id: interaction_id.clone(),
        thread_id: thread_id.clone(),
        title: "Install?".into(),
        options: kg_core::Workspace::confirm_options("Install", kg_core::ConfirmRole::Primary),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    });
    let cancel = |id, receipt| ClientFrame::CancelQuestion {
        id,
        thread_id: thread_id.clone(),
        interaction_id: interaction_id.clone(),
        receipt,
    };
    let result = send_and_reply(&mut paired, &cancel(1, None));
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("requires an approval receipt")),
        "{result:?}"
    );
    let fields = BTreeMap::new();
    let prompt = "Install?";
    let mut wrong_thread = receipt_with(
        &key,
        host_id,
        hash,
        ReceiptSpec {
            action: "cancel",
            thread_id: "t2",
            interaction_id: &interaction_id.0,
            option_id: kg_domain::InteractionOption::CANCEL,
            prompt,
            fields: &fields,
        },
    );
    wrong_thread.sign(&key);
    let result = send_and_reply(&mut paired, &cancel(2, Some(wrong_thread)));
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("thread")),
        "{result:?}"
    );
    let mut empty = receipt_with(
        &key,
        host_id,
        hash,
        ReceiptSpec {
            action: "cancel",
            thread_id: "t1",
            interaction_id: &interaction_id.0,
            option_id: kg_domain::InteractionOption::CANCEL,
            prompt,
            fields: &fields,
        },
    );
    empty.sign(&key);
    let result = send_and_reply(&mut paired, &cancel(3, Some(empty)));
    assert_eq!(result, Ok(Box::new(OpResult::Done)));
    drop(dir);
}

#[test]
fn since_seq_replay_over_the_outbound_queue_cap_does_not_disconnect() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let thread = ThreadId("thr_replay".into());
    let total = 4000u64;
    *kg_process::lock(&host.replay) = (1..=total)
        .map(|seq| kg_domain::Event {
            thread_id: thread.clone(),
            seq,
            at: Timestamp(i64::try_from(seq).unwrap()),
            kind: kg_domain::EventKind::Idle,
        })
        .collect();
    let (_socket_dir, name) = test_name("replay-cap");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::ThreadEvents {
            thread_id: thread.clone(),
        }],
        since_seq: Some(0),
    });
    let mut seen = 0u64;
    while seen < total {
        let HostFrame::Event(kg_protocol::HostEvent::ThreadEvent { event, .. }) = client.frame()
        else {
            panic!("expected replayed thread event at {seen}");
        };
        seen = event.seq;
    }
    assert_eq!(seen, total);
    drop(dir);
}

#[test]
fn unsubscribe_clears_thread_cursor_for_replay_from_zero() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let thread = ThreadId("thr_resubscribe".into());
    *kg_process::lock(&host.replay) = (1..=3)
        .map(|seq| kg_domain::Event {
            thread_id: thread.clone(),
            seq,
            at: Timestamp(i64::try_from(seq).unwrap()),
            kind: kg_domain::EventKind::Idle,
        })
        .collect();
    let (_socket_dir, name) = test_name("resubscribe");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    let subscribe = || ClientFrame::Subscribe {
        topics: vec![Topic::ThreadEvents {
            thread_id: thread.clone(),
        }],
        since_seq: Some(0),
    };
    client.send(&subscribe());
    for seq in 1..=3u64 {
        let HostFrame::Event(HostEvent::ThreadEvent { event, .. }) = client.frame() else {
            panic!("expected replayed event {seq}");
        };
        assert_eq!(event.seq, seq);
    }
    client.send(&ClientFrame::Unsubscribe {
        topics: vec![Topic::ThreadEvents {
            thread_id: thread.clone(),
        }],
    });
    *kg_process::lock(&host.replay_delay) = Some(Duration::from_millis(50));
    client.send(&subscribe());
    thread::sleep(Duration::from_millis(500));
    client.send(&ClientFrame::Ping { seq: 41 });
    let mut replayed = Vec::new();
    loop {
        match client.frame() {
            HostFrame::Pong { seq: 41 } => break,
            HostFrame::Event(HostEvent::ThreadEvent { event, .. }) => replayed.push(event.seq),
            other => panic!("unexpected frame {other:?}"),
        }
    }
    assert_eq!(replayed, vec![1, 2, 3]);
    drop(dir);
}

#[test]
fn local_cli_confirms_a_redeemed_device_but_tcp_cli_cannot() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("confirm-local");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let challenge = auth.start_pairing("phone").unwrap();
    let key = SigningKeypair::from_seed([71; 32]);
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload(&[9; 32], &challenge.ticket, &device_id, "phone");
    let signature = kg_domain::hex::encode(&key.sign(Domain::PairRedeem, &payload));
    auth.redeem_pairing(
        &challenge.ticket,
        &device_id.to_string(),
        "phone",
        &[9; 32],
        &signature,
    )
    .unwrap();
    let (mut local, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    local.send(&ClientFrame::PairConfirm {
        id: 1,
        code: device_id.to_string(),
    });
    let confirmed = parse_text_reply(local.frame());
    assert_eq!(confirmed["id"], device_id.to_string());
    assert_eq!(confirmed["scope"], "operator");
    assert!(confirmed.get("token").is_none());
    assert!(auth.is_device_active(&device_id));

    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let mut tcp = noise_ik(addr, &key, &auth.identity().verifying_key());
    tcp.write_frame_line(&ClientHello {
        protocol: PROTOCOL_VERSION,
        role: ClientRole::Cli,
        token: Some(host_token(&dir)),
        client: "tcp-cli".into(),
        capabilities: Capabilities::default(),
    })
    .unwrap();
    let line = tcp.read_frame_line().unwrap().unwrap();
    let _: ServerHello = decode_line(&line).unwrap();
    tcp.write_frame_line(&ClientFrame::PairConfirm {
        id: 2,
        code: "000000".into(),
    })
    .unwrap();
    let line = tcp.read_frame_line().unwrap().unwrap();
    let HostFrame::Reply { result, .. } = decode_line(&line).unwrap() else {
        panic!("expected a refusal");
    };
    let result: Result<Box<OpResult>, OpError> = result.into();
    assert!(matches!(result, Err(OpError::Invalid(message)) if message == WINDOW_ONLY));
    drop(dir);
}

#[test]
fn pair_start_advertise_overrides_bound_endpoint_and_host_listener_sets_it() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    auth.set_endpoint("127.0.0.1:4312".into());
    let (_socket_dir, name) = test_name("advertise");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut cli, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    cli.send(&ClientFrame::PairStart {
        id: 1,
        label: "phone".into(),
        advertise: Some("192.168.1.20:4312".into()),
        auto_confirm: false,
    });
    let challenge = parse_text_reply(cli.frame());
    assert_eq!(
        challenge["endpoints"],
        serde_json::json!(["192.168.1.20:4312"])
    );
    let uri = challenge["uri"].as_str().unwrap();
    assert!(uri.contains("e=192.168.1.20:4312"), "{uri}");
    assert!(!uri.contains("127.0.0.1"), "{uri}");

    let (listener_dir, listener_auth) = auth_dir();
    let advertise: Advertise = "192.168.1.20:4312".parse().unwrap();
    start_with_auth_advertise(
        Listen::Addr("0.0.0.0:0".parse().unwrap()),
        Arc::clone(&host) as Arc<dyn Host>,
        Arc::clone(&listener_auth),
        Some(advertise),
    )
    .unwrap();
    assert_eq!(
        listener_auth.endpoints(),
        vec!["192.168.1.20:4312".to_owned()]
    );
    drop(listener_dir);
    drop(dir);
}

#[test]
fn auto_confirm_pair_start_activates_a_redeemed_device() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("auto-confirm");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (mut local, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    local.send(&ClientFrame::PairStart {
        id: 1,
        label: "phone".into(),
        advertise: None,
        auto_confirm: true,
    });
    let challenge = parse_text_reply(local.frame());
    let ticket = challenge["ticket"].as_str().unwrap().to_owned();
    let key = SigningKeypair::from_seed([72; 32]);
    let mut stream = noise_ik(addr, &key, &auth.identity().verifying_key());
    let hash = stream.handshake_hash();
    stream
        .write_frame_line(&redeeming_frame(2, &ticket, &key, &hash, "phone"))
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let HostFrame::PairRedeemed { scope, .. } = decode_line(&line).unwrap() else {
        panic!("expected pair redeemed");
    };
    assert_eq!(scope, DeviceScope::Operator);
    assert!(auth.is_device_active(&key.verifying_key().device_id()));
    drop(dir);
}

#[test]
fn slow_replay_does_not_stall_ping_frames() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let thread = ThreadId("thr_slow".into());
    *kg_process::lock(&host.replay) = (1..=2)
        .map(|seq| kg_domain::Event {
            thread_id: thread.clone(),
            seq,
            at: Timestamp(i64::try_from(seq).unwrap()),
            kind: kg_domain::EventKind::Idle,
        })
        .collect();
    *kg_process::lock(&host.replay_delay) = Some(Duration::from_millis(500));
    let (_socket_dir, name) = test_name("slow-replay");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut client, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    client.send(&ClientFrame::Subscribe {
        topics: vec![Topic::ThreadEvents {
            thread_id: thread.clone(),
        }],
        since_seq: Some(0),
    });
    client.send(&ClientFrame::Ping { seq: 77 });
    assert_eq!(client.frame(), HostFrame::Pong { seq: 77 });
    for seq in 1..=2u64 {
        let HostFrame::Event(HostEvent::ThreadEvent { event, .. }) = client.frame() else {
            panic!("expected replayed event {seq}");
        };
        assert_eq!(event.seq, seq);
    }
    drop(dir);
}

#[test]
fn revocation_during_subscribe_disconnects_after_registration() {
    let (dir, auth) = auth_dir();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let host = AuthHost::with_subscribe_gate(entered_tx, release_rx);
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, device) = pair_for_test(&auth, "phone");
    let auth_thread = Arc::clone(&auth);
    let client = thread::spawn(move || {
        let mut stream = noise_ik(addr, &key, &auth_thread.identity().verifying_key());
        let line = send_ui_hello(&mut stream);
        assert!(decode_line::<ServerHello>(&line).is_ok());
        stream
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("server entered the subscribe barrier");
    assert!(auth.revoke_pairing(&device.id.to_string()).unwrap());
    release_tx.send(()).unwrap();
    let mut stream = client.join().unwrap();
    assert_eq!(stream.read_frame_line().unwrap(), None);
    assert!(!auth.is_device_active(&device.id));
    drop(dir);
}

#[test]
fn revoking_an_already_revoked_device_still_disconnects_its_session() {
    let (dir, auth) = auth_dir();
    let (_key, device) = pair_for_test(&auth, "phone");
    assert!(auth.revoke_pairing(&device.id.to_string()).unwrap());
    let outgoing: super::transport::BoxWrite = Box::pin(tokio::io::sink());
    let (session, _stopped) = Session::open(
        Outgoing::Plain(outgoing),
        SessionOptions {
            permissions: Permissions::NONE,
            capabilities: Capabilities::default(),
            peer: SessionPeer {
                device_id: Some(device.id),
                pubkey: Some(device.pubkey),
                handshake_hash: Some([0; 32]),
            },
            active: Some(Arc::clone(auth.active_sessions())),
            host: None,
        },
    );
    assert!(!session.is_closed());
    assert!(!auth.revoke_pairing(&device.id.to_string()).unwrap());
    assert!(session.is_closed());
    drop(dir);
}

#[test]
fn viewer_device_can_read_but_cannot_mutate_state() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, device) = pair_viewer_for_test(&auth, "viewer");
    assert_eq!(device.scope, DeviceScope::Viewer);
    let (mut stream, hello, _) = paired_ui(addr, &auth, &key);
    assert_eq!(hello.scope, Some(DeviceScope::Viewer));
    let read = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 1,
            op: Box::new(Op::Sidebar),
        },
    );
    assert_eq!(read, Ok(Box::new(OpResult::Done)));
    let input = Op::Thread(ThreadOp::Input {
        id: ThreadId("t1".into()),
        terminal: None,
        text: "hello".into(),
        attachments: Vec::new(),
    });
    let write = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 2,
            op: Box::new(input),
        },
    );
    assert!(
        matches!(&write, Err(OpError::Invalid(message)) if message.contains("read-only")),
        "{write:?}"
    );
    drop(dir);
}

#[test]
fn viewer_device_cannot_export_the_keymap_to_a_path() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_viewer_for_test(&auth, "viewer");
    let (mut stream, _, _) = paired_ui(addr, &auth, &key);
    let export = |path: Option<&str>| {
        Op::Keymap(kg_domain::KeymapOp::Export {
            path: path.map(std::path::PathBuf::from),
        })
    };
    let refused = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 1,
            op: Box::new(export(Some("/tmp/kg-keymap.json"))),
        },
    );
    assert!(
        matches!(&refused, Err(OpError::Invalid(message)) if message.contains("read-only")),
        "{refused:?}"
    );
    let stdio = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 2,
            op: Box::new(export(None)),
        },
    );
    assert_eq!(stdio, Ok(Box::new(OpResult::Done)));
    drop(dir);
}

#[test]
fn confirming_a_viewer_disconnects_it_and_reconnects_as_operator() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, device) = pair_viewer_for_test(&auth, "viewer");
    assert_eq!(device.scope, DeviceScope::Viewer);
    let (mut stream, hello, _) = paired_ui(addr, &auth, &key);
    assert_eq!(hello.scope, Some(DeviceScope::Viewer));
    let input = Op::Thread(ThreadOp::Input {
        id: ThreadId("t1".into()),
        terminal: None,
        text: "hello".into(),
        attachments: Vec::new(),
    });
    let refused = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 1,
            op: Box::new(input.clone()),
        },
    );
    assert!(
        matches!(&refused, Err(OpError::Invalid(message)) if message.contains("read-only")),
        "{refused:?}"
    );
    let confirmed = auth.confirm_pending(&device.id.to_string()).unwrap();
    assert_eq!(confirmed.scope, DeviceScope::Operator);
    assert_eq!(
        stream.read_frame_line().unwrap(),
        None,
        "a live viewer session disconnects when the device is confirmed"
    );
    let (mut stream, hello, _) = paired_ui(addr, &auth, &key);
    assert_eq!(hello.scope, Some(DeviceScope::Operator));
    let allowed = send_and_reply(
        &mut stream,
        &ClientFrame::Dispatch {
            id: 2,
            op: Box::new(input),
        },
    );
    assert_eq!(allowed, Ok(Box::new(OpResult::Done)));
    drop(dir);
}

#[test]
fn stopping_the_listener_during_subscribe_disconnects_after_registration() {
    use kg_ui::RemoteControl as _;

    let (dir, auth) = auth_dir();
    let (parked, parked_rx) = std::sync::mpsc::channel();
    let (resume, resume_rx) = std::sync::mpsc::channel();
    let host = AuthHost::with_subscribe_gate(parked, resume_rx);
    let (control, addr) = live_remote_host(&host, &auth);
    let (client_key, _) = pair_for_test(&auth, "listener-stop");
    let client_auth = Arc::clone(&auth);
    let dialer = thread::spawn(move || {
        let mut stream = noise_ik(addr, &client_key, &client_auth.identity().verifying_key());
        let line = send_ui_hello(&mut stream);
        assert!(decode_line::<ServerHello>(&line).is_ok());
        stream
    });
    parked_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("server entered the subscribe barrier");
    assert!(!control.set_enabled(false).enabled);
    resume.send(()).unwrap();
    let mut stream = dialer.join().unwrap();
    assert_eq!(stream.read_frame_line().unwrap(), None);
    drop(dir);
}

#[test]
fn remote_sessions_cannot_quit_or_update_the_host() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut stream, _, _) = paired_ui(addr, &auth, &key);
    for (id, op) in [
        (1, Op::Window(WindowOp::Quit)),
        (2, Op::Update(UpdateOp::Status)),
    ] {
        let result = send_and_reply(
            &mut stream,
            &ClientFrame::Dispatch {
                id,
                op: Box::new(op),
            },
        );
        assert!(
            matches!(&result, Err(OpError::Invalid(message)) if message.contains("remote sessions cannot quit or update")),
            "{result:?}"
        );
    }
    drop(dir);
}

#[test]
fn remote_operator_can_list_and_self_revoke_but_not_revoke_another_device() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let (key, device) = pair_for_test(&auth, "phone");
    let (_other_key, other) = pair_for_test(&auth, "tablet");
    let (mut stream, _, _) = paired_ui(addr, &auth, &key);

    stream
        .write_frame_line(&ClientFrame::PairList { id: 1 })
        .unwrap();
    let frame: HostFrame = decode_line(&stream.read_frame_line().unwrap().unwrap()).unwrap();
    let list = parse_text_reply(frame);
    assert!(list.as_array().is_some_and(|devices| {
        devices
            .iter()
            .any(|entry| entry["id"] == device.id.to_string())
            && devices
                .iter()
                .any(|entry| entry["id"] == other.id.to_string())
    }));

    let result = send_and_reply(
        &mut stream,
        &ClientFrame::PairRevoke {
            id: 2,
            device_id: other.id.to_string(),
        },
    );
    assert!(
        matches!(&result, Err(OpError::Invalid(message)) if message.contains("owner")),
        "{result:?}"
    );
    assert!(auth.is_device_active(&other.id));

    stream
        .write_frame_line(&ClientFrame::PairRevoke {
            id: 3,
            device_id: device.id.to_string(),
        })
        .unwrap();
    assert_eq!(stream.read_frame_line().unwrap(), None);
    assert!(!auth.is_device_active(&device.id));
    drop(dir);
}

#[test]
fn local_cli_without_the_host_token_cannot_start_pairing() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("pair-token");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut anonymous, _) = TestClient::hello(&name, ClientRole::Cli, None);
    anonymous.send(&ClientFrame::PairStart {
        id: 1,
        label: "phone".into(),
        advertise: None,
        auto_confirm: false,
    });
    assert!(matches!(anonymous.reply(1), Err(OpError::Invalid(message)) if message == WINDOW_ONLY));
    let (mut local, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    local.send(&ClientFrame::PairStart {
        id: 2,
        label: "phone".into(),
        advertise: None,
        auto_confirm: false,
    });
    let challenge = parse_text_reply(local.frame());
    assert_eq!(challenge["label"], "phone");
    assert!(
        challenge["code"]
            .as_str()
            .is_some_and(|code| code.len() == 6)
    );
    drop(dir);
}

#[test]
fn pair_confirm_before_redemption_does_not_mint_a_device() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("confirm-unredeemed");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );
    let (mut local, _) = TestClient::hello(&name, ClientRole::Cli, Some(host_token(&dir)));
    local.send(&ClientFrame::PairStart {
        id: 1,
        label: "phone".into(),
        advertise: None,
        auto_confirm: false,
    });
    let challenge = parse_text_reply(local.frame());
    let code = challenge["code"].as_str().unwrap();
    local.send(&ClientFrame::PairConfirm {
        id: 2,
        code: code.to_owned(),
    });
    assert!(matches!(local.reply(2), Err(OpError::Failed(_))));
    local.send(&ClientFrame::PairList { id: 3 });
    let list = parse_text_reply(local.frame());
    assert_eq!(list, serde_json::json!([]));
    drop(dir);
}

#[test]
fn preauth_ping_is_refused() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server(Arc::clone(&host) as Arc<dyn Host>, Arc::clone(&auth));
    let key = SigningKeypair::from_seed([33; 32]);
    let mut stream = noise_ik(addr, &key, &auth.identity().verifying_key());
    stream
        .write_frame_line(&ClientFrame::Ping { seq: 1 })
        .unwrap();
    let line = stream.read_frame_line().unwrap().unwrap();
    let error: OpError = decode_line(&line).unwrap();
    assert!(matches!(error, OpError::Invalid(_)), "{error:?}");
    assert_eq!(stream.read_frame_line().unwrap(), None);
    drop(dir);
}

#[test]
fn idle_preauth_connections_time_out_and_leave_paired_sessions_reachable() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let addr = loopback_server_timeout(
        Arc::clone(&host) as Arc<dyn Host>,
        Arc::clone(&auth),
        Duration::from_millis(100),
    );
    let mut idle = Vec::new();
    for _ in 0..64 {
        if let Ok(stream) = TcpStream::connect(addr) {
            idle.push(stream);
        }
    }
    thread::sleep(Duration::from_millis(350));
    let (key, _) = pair_for_test(&auth, "phone");
    let (_stream, hello, _) = paired_ui(addr, &auth, &key);
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    drop(idle);
    drop(dir);
}

#[test]
fn remote_host_status_surfaces_pending_device_and_confirm_requires_redemption() {
    use kg_ui::RemoteControl as _;

    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (control, addr) = live_remote_host(&host, &auth);
    let status = control.refresh_pairing();
    let uri = kg_protocol::PairingUri::parse(status.pairing_uri.as_deref().unwrap()).unwrap();
    assert!(status.pending_device_id.is_none());
    assert!(status.pending_fingerprint.is_none());
    let refused = control.confirm_pairing();
    assert!(refused.error.is_some());

    let key = SigningKeypair::generate();
    let mut stream = noise_ik(addr, &key, &auth.identity().verifying_key());
    let hash = stream.handshake_hash();
    stream
        .write_frame_line(&redeeming_frame(1, &uri.ticket, &key, &hash, "phone"))
        .unwrap();
    let reply = stream.read_frame_line().unwrap().unwrap();
    let HostFrame::PairRedeemed { device_id, .. } = decode_line(&reply).unwrap() else {
        panic!("expected pair redeemed");
    };
    let status = control.status();
    assert_eq!(
        status.pending_device_id.as_deref(),
        Some(device_id.as_str())
    );
    let fingerprint = status.pending_fingerprint.expect("fingerprint");
    assert_eq!(fingerprint.len(), 16);

    let confirmed = control.confirm_pairing();
    assert!(confirmed.error.is_none());
    assert!(confirmed.pairing_uri.is_none());
    assert!(confirmed.pending_device_id.is_none());
    let id: kg_protocol::DeviceId = device_id.parse().unwrap();
    assert!(auth.is_device_active(&id));
    assert_eq!(confirmed.devices.len(), 1);
    assert_eq!(confirmed.devices[0].id, device_id);
    assert_eq!(confirmed.devices[0].label, "Remote device");
    assert_eq!(confirmed.devices[0].scope, "operator");
    assert_eq!(confirmed.devices[0].fingerprint.len(), 16);
    let revoked = control.revoke_device(&device_id);
    assert!(revoked.error.is_none());
    assert!(revoked.devices.is_empty());
    assert!(!auth.is_device_active(&id));
    drop(dir);
}

#[test]
fn remote_host_pairs_with_a_link_saves_an_alias_and_removes_it() {
    use kg_ui::RemoteControl as _;

    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (control, addr) = live_remote_host(&host, &auth);
    let status = control.refresh_pairing();
    let uri = status.pairing_uri.expect("pairing uri");
    let pairing = control.pair_remote(&uri, "build-server");
    assert_eq!(pairing.remote_pairing.as_deref(), Some("build-server"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        let status = control.status();
        if !status.remote_hosts.is_empty() || status.remote_error.is_some() {
            break status;
        }
        assert!(Instant::now() < deadline, "pairing timed out");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.remote_error, None);
    assert_eq!(status.remote_hosts.len(), 1);
    assert_eq!(status.remote_hosts[0].alias, "build-server");
    assert_eq!(status.remote_hosts[0].host_id, auth.host_id().to_string());
    assert_eq!(status.remote_hosts[0].endpoint, addr.to_string());
    let removed = control.remove_remote("build-server");
    assert_eq!(removed.remote_error, None);
    assert!(removed.remote_hosts.is_empty());
    assert!(crate::socket::hosts::load_alias(dir.path(), "build-server").is_err());
    drop(dir);
}

#[test]
fn host_alias_debug_redacts_its_token() {
    let alias = crate::socket::hosts::HostAlias {
        host_id: "host".into(),
        endpoint: "127.0.0.1:8766".into(),
        token: Some("secret-token".into()),
    };
    let debug = format!("{alias:?}");
    assert!(!debug.contains("secret-token"));
    assert!(debug.contains("[redacted]"));
}

#[test]
fn disabling_host_listener_disconnects_live_sessions() {
    use kg_ui::RemoteControl as _;

    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (control, addr) = live_remote_host(&host, &auth);
    let (key, _) = pair_for_test(&auth, "phone");
    let (mut stream, _, _) = paired_ui(addr, &auth, &key);
    let status = control.set_enabled(false);
    assert!(!status.enabled);
    assert_eq!(stream.read_frame_line().unwrap(), None);
    drop(dir);
}
