use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use async_channel::Receiver;
use kg_core::{
    CoreEvent, CoreEventBus, CoreEventSubscription, PreferenceBus, PreferenceSubscription,
    WorkspaceEvent, WorkspaceSnapshot,
};
use kg_domain::{
    Op, OpError, OpResult, PendingInteraction, PendingInteractionId, PreferenceChanged, ProjectId,
    ThreadId, Timestamp,
};
use kg_protocol::{
    AnswerTarget, Capabilities, ClientFrame, ClientHello, ClientRole, GridSnapshot, HostEvent,
    HostFrame, NotificationEvent, PROTOCOL_VERSION, ServerHello, Topic, encode_line,
};

use super::*;
use crate::local_socket::Stream;
use crate::socket::v1;
use crate::socket::v1::transport::Conn;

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
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let host = Arc::clone(&host);
            let auth = auth.clone();
            thread::spawn(move || {
                let conn = Conn::local(stream);
                let _ = v1::accept(conn, &host, auth.as_ref());
            });
        }
    });
}

struct TestClient {
    reader: BufReader<Conn>,
    writer: Conn,
}

impl TestClient {
    fn hello(name: &OsStr, role: ClientRole, token: Option<String>) -> (Self, ServerHello) {
        let conn = Conn::local(Stream::connect(name).unwrap());
        let mut client = Self {
            reader: BufReader::new(conn.clone()),
            writer: conn,
        };
        write_frame(
            &mut client.writer,
            &ClientHello {
                protocol: PROTOCOL_VERSION,
                role,
                token,
                client: "kg-test".into(),
                capabilities: Capabilities::default(),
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
    preferences: PreferenceBus,
    snapshot: Mutex<Arc<WorkspaceSnapshot>>,
    pending: Mutex<Vec<PendingInteraction>>,
    answers: Mutex<Vec<String>>,
    terminal: Mutex<Vec<Option<u32>>>,
    barrier: Option<Arc<Barrier>>,
    dispatch_threads: Mutex<Vec<Option<String>>>,
    snapshot_for: Mutex<Vec<(bool, bool)>>,
}

impl AuthHost {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            bus: CoreEventBus::new(16),
            preferences: PreferenceBus::new(16),
            snapshot: Mutex::new(Arc::new(WorkspaceSnapshot {
                generation: 1,
                projects: Vec::new(),
                environments: Vec::new(),
                threads: Vec::new(),
                sections: Vec::new(),
                saved_programs: Vec::new(),
            })),
            pending: Mutex::new(vec![sample_approval()]),
            answers: Mutex::new(Vec::new()),
            terminal: Mutex::new(Vec::new()),
            barrier: None,
            dispatch_threads: Mutex::new(Vec::new()),
            snapshot_for: Mutex::new(Vec::new()),
        })
    }

    fn with_barrier(barrier: Arc<Barrier>) -> Arc<Self> {
        let host = Self::new();
        let mut host = Arc::try_unwrap(host).unwrap_or_else(|_| panic!("unique host"));
        host.barrier = Some(barrier);
        Arc::new(host)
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
            capabilities_v2: None,
        }
    }

    fn snapshot(&self) -> Result<HostSnapshot, OpError> {
        Ok(HostSnapshot {
            workspace: Arc::clone(&kg_process::lock(&self.snapshot)),
            pending: kg_process::lock(&self.pending).clone(),
        })
    }

    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<EventSnapshot, OpError> {
        kg_process::lock(&self.snapshot_for).push((workspace, pending));
        let snapshot = self.snapshot()?;
        Ok(EventSnapshot {
            workspace: workspace.then_some(snapshot.workspace),
            pending: pending.then_some(snapshot.pending),
        })
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        Ok(self.bus.subscribe())
    }

    fn subscribe_preferences(&self) -> Option<PreferenceSubscription> {
        Some(self.preferences.subscribe())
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
    });
    assert!(matches!(cli.reply(2), Err(OpError::Invalid(_))));
    assert!(kg_process::lock(&host.answers).is_empty());

    assert_ui_refused(&name, Some(host_token(&dir)));
}

#[test]
fn local_ui_and_paired_tokens_accept_ui_role_and_person_answers() {
    let (dir, auth) = auth_dir();
    let host = AuthHost::new();
    let (_socket_dir, name) = test_name("ui-auth");
    spawn_server(
        &name,
        Arc::clone(&host) as Arc<dyn Host>,
        Some(Arc::clone(&auth)),
    );

    let (mut ui, _) = TestClient::hello(&name, ClientRole::Ui, Some(auth.local_ui_token()));
    ui.send(&ClientFrame::Subscribe {
        topics: vec![Topic::Workspace, Topic::Interactions],
        since_seq: None,
    });
    let HostFrame::Snapshot { pending, .. } = ui.frame() else {
        panic!("expected a snapshot");
    };
    assert_eq!(pending, vec![sample_approval()]);

    ui.send(&ClientFrame::PersonAnswer {
        id: 3,
        target: AnswerTarget::Thread {
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("int_1".into()),
        },
        option_id: "approve".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(matches!(ui.reply(3), Ok(result) if *result == OpResult::Done));
    ui.send(&ClientFrame::PersonAnswer {
        id: 4,
        target: AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("appr_1".into()),
        },
        option_id: "approve".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(matches!(ui.reply(4), Ok(result) if *result == OpResult::Done));
    ui.send(&ClientFrame::CancelQuestion {
        id: 5,
        thread_id: ThreadId("t1".into()),
        interaction_id: PendingInteractionId("int_1".into()),
    });
    assert!(matches!(ui.reply(5), Ok(result) if *result == OpResult::Done));
    ui.send(&ClientFrame::ApproveSetup {
        id: 6,
        project_id: ProjectId("p1".into()),
        hash: "abc".into(),
        run: true,
        receipt: None,
    });
    assert!(matches!(ui.reply(6), Ok(result) if *result == OpResult::Done));
    assert_eq!(
        *kg_process::lock(&host.answers),
        vec![
            "thread:t1:int_1:approve",
            "standalone:appr_1:approve",
            "cancel:t1:int_1",
            "setup:p1:abc:true",
        ]
    );

    ui.send(&ClientFrame::PairStart {
        id: 7,
        label: "phone".into(),
    });
    let challenge = parse_text_reply(ui.frame());
    let code = challenge["code"].as_str().unwrap().to_owned();
    assert_eq!(challenge["label"], "phone");
    ui.send(&ClientFrame::PairConfirm { id: 8, code });
    let confirmed = parse_text_reply(ui.frame());
    let paired_token = confirmed["token"].as_str().unwrap().to_owned();
    let device_id = confirmed["id"].as_str().unwrap().to_owned();
    ui.send(&ClientFrame::PairList { id: 9 });
    let list = parse_text_reply(ui.frame());
    assert_eq!(list[0]["id"], device_id);

    let (mut paired, _) = TestClient::hello(&name, ClientRole::Ui, Some(paired_token.clone()));
    paired.send(&ClientFrame::PersonAnswer {
        id: 10,
        target: AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("appr_1".into()),
        },
        option_id: "decline".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(matches!(paired.reply(10), Ok(result) if *result == OpResult::Done));

    ui.send(&ClientFrame::PairRevoke {
        id: 11,
        device_id: device_id.clone(),
    });
    let revoked = parse_text_reply(ui.frame());
    assert_eq!(revoked["revoked"], true);
    assert_ui_refused(&name, Some(paired_token));
    drop(dir);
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
    });
    assert!(matches!(cli.reply(12), Err(OpError::Invalid(message)) if message == WINDOW_ONLY));
    assert!(kg_process::lock(&host.answers).is_empty());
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
    let HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected a snapshot");
    };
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
    let conn = Conn::local(Stream::connect(name).unwrap());
    let mut writer = conn.clone();
    let mut reader = BufReader::new(conn);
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
    let HostFrame::Snapshot { .. } = cli.frame() else {
        panic!("expected a snapshot");
    };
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
                HostEvent::PendingChanged { .. } | HostEvent::WorkspaceChanged { .. },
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
    let HostFrame::Snapshot { .. } = client.frame() else {
        panic!("expected a snapshot");
    };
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

    assert!(host.preferences.publish(PreferenceChanged {
        key: "density".into(),
        value: serde_json::json!("compact"),
    }));
    assert!(host.preferences.publish(PreferenceChanged {
        key: "notify".into(),
        value: serde_json::json!("asks"),
    }));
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
    assert!(host.preferences.publish(PreferenceChanged {
        key: "notify".into(),
        value: serde_json::json!("asks"),
    }));
    client.send(&ClientFrame::Dispatch {
        id: 1,
        op: Box::new(Op::Sidebar),
    });
    let HostFrame::Reply { id, .. } = client.frame() else {
        panic!("cli received an unsolicited push frame");
    };
    assert_eq!(id, 1);
}
