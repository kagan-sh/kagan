use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use kg_client::{Client, ClientError, ClientEvent, EventStream, HostSnapshot, NoiseConfig};
use kg_core::{Runtime, Workspace, WorkspaceHandle};
use kg_domain::{
    EnvironmentSpec, Link, Op, OpError, OpResult, PendingInteraction, Project, ProjectId,
    ProjectOp, Run, Thread, ThreadId, ThreadOp,
};
use kg_protocol::{AnswerTarget, CompactGrid, HostId, SigningKeypair, VerifyingPubkey};
use serde_json::json;

use crate::app::requests::{AppHost, Request, serve_requests};
use crate::socket::{
    host_listener::{Listen, start_with_auth},
    v1::HostAuth,
};

struct TestHost {
    dir: tempfile::TempDir,
    handle: WorkspaceHandle,
    _runtime: Runtime,
    _auth: Arc<HostAuth>,
    addr: SocketAddr,
    host_key: VerifyingPubkey,
    _host_id: HostId,
    device_seed: [u8; 32],
}

impl TestHost {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let runtime = kg_core::tokio_runtime();
        let handle = futures::executor::block_on(kg_core::open_workspace(
            data.clone(),
            PathBuf::from("kg"),
            None,
            runtime.clone(),
        ))
        .unwrap();
        let (requests, incoming) = async_channel::unbounded::<Request>();
        let serve_handle = handle.clone();
        let serve_runtime = runtime.clone();
        std::thread::spawn(move || {
            serve_requests(&incoming, &serve_handle, &serve_runtime, false, None);
        });
        let auth = Arc::new(HostAuth::load_or_create(data).unwrap());
        let host: Arc<dyn crate::socket::v1::Host> = Arc::new(AppHost {
            requests,
            host_id: auth.host_id().to_string(),
        });
        let addr = start_with_auth(Listen::Port(0), host, Arc::clone(&auth)).unwrap();
        let challenge = auth.start_pairing("client").unwrap();
        let (_device, token) = auth.confirm_pairing(&challenge.code).unwrap();
        let seed: [u8; 32] = kg_domain::hex::decode(&token).unwrap().try_into().unwrap();
        let host_key = auth.identity().verifying_key();
        let host_id = auth.host_id();
        Self {
            dir,
            handle,
            _runtime: runtime,
            _auth: auth,
            addr,
            host_key,
            _host_id: host_id,
            device_seed: seed,
        }
    }

    async fn client(&self) -> Client {
        let mut config = NoiseConfig::new(
            self.addr.to_string(),
            SigningKeypair::from_seed(self.device_seed),
            self.host_key,
        );
        config.reconnect_delay = Duration::from_millis(500);
        Client::connect_noise(config).await.unwrap()
    }

    fn host_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<CompactGrid> {
        self.handle
            .read(|workspace, _| {
                workspace
                    .grid(thread_id, terminal)
                    .map(|grid| CompactGrid::from_grid(grid.as_ref()))
            })
            .unwrap()
    }

    fn host_grid_snapshot(&self, thread_id: &ThreadId) -> Option<kg_domain::Grid> {
        self.handle
            .read(|workspace, _| workspace.grid(thread_id, None).map(|grid| (*grid).clone()))
            .unwrap()
    }

    async fn dispatch(&self, op: Op) -> OpResult {
        self.handle.dispatch(op).await.unwrap()
    }
}

impl Drop for TestHost {
    fn drop(&mut self) {
        self.handle.end_programs();
    }
}

fn shell_program() -> String {
    if cfg!(windows) {
        "cmd.exe".into()
    } else {
        "/bin/sh".into()
    }
}

fn new_project_folder(host: &TestHost, name: &str) -> PathBuf {
    let folder = host.dir.path().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

async fn add_project(client: &Client, folder: &Path) -> Project {
    let result = client
        .dispatch(Op::Project(ProjectOp::Add {
            path: folder.to_path_buf(),
        }))
        .await
        .unwrap();
    let OpResult::Project(project) = result else {
        panic!("expected a project, got {result:?}");
    };
    project
}

async fn run_thread(client: &Client, project_id: ProjectId, title: &str) -> Thread {
    let result = client
        .dispatch(Op::Thread(ThreadOp::Run(Box::new(Run {
            project_id,
            program: shell_program(),
            link: Link::Terminal,
            title: Some(title.into()),
            environment: EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))))
        .await
        .unwrap();
    let OpResult::Thread(thread) = result else {
        panic!("expected a thread, got {result:?}");
    };
    thread
}

async fn wait_event(
    stream: &mut EventStream,
    mut matches: impl FnMut(&ClientEvent) -> bool,
) -> ClientEvent {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let event = stream
                .recv()
                .await
                .unwrap_or_else(|| panic!("event stream closed"));
            if matches(&event) {
                return event;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for a client event"))
}

async fn wait_snapshot(
    client: &Client,
    mut matches: impl FnMut(&HostSnapshot) -> bool,
) -> HostSnapshot {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let snapshot = client.snapshot();
            if matches(&snapshot) {
                return snapshot;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for a snapshot"))
}

fn host_error(error: ClientError) -> OpError {
    match error {
        ClientError::Host(error) => error,
        other => panic!("expected a host error, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_snapshot_dispatch_and_workspace_deltas() {
    let host = TestHost::new();
    let client = host.client().await;
    assert!(client.is_connected());
    let mut events = client.events();
    let initial = client.snapshot();
    assert_eq!(initial.needs_count(), 0);
    let folder = new_project_folder(&host, "project");
    let project = add_project(&client, &folder).await;
    let delta = wait_event(&mut events, |event| {
        matches!(event, ClientEvent::Workspace { delta: true, .. })
    })
    .await;
    assert!(matches!(delta, ClientEvent::Workspace { delta: true, .. }));
    let snapshot = wait_snapshot(&client, |snapshot| {
        snapshot.projects.iter().any(|item| item.id == project.id)
    })
    .await;
    assert!(
        snapshot
            .sidebar()
            .projects
            .iter()
            .any(|item| item.id == project.id)
    );
    let OpResult::Projects(listed) = client.dispatch(Op::Project(ProjectOp::List)).await.unwrap()
    else {
        panic!("expected projects");
    };
    assert!(listed.iter().any(|item| item.id == project.id));
    let thread = run_thread(&client, project.id.clone(), "client-thread").await;
    let snapshot = wait_snapshot(&client, |snapshot| {
        snapshot.threads.iter().any(|item| item.id == thread.id)
    })
    .await;
    let sidebar = snapshot.sidebar();
    assert!(sidebar.threads.iter().any(|item| item.id == thread.id));
    let OpResult::Threads(threads) = client
        .dispatch(Op::Thread(ThreadOp::List {
            project_id: Some(project.id.clone()),
            archived: None,
            limit: None,
            before: None,
        }))
        .await
        .unwrap()
    else {
        panic!("expected threads");
    };
    assert!(threads.iter().any(|item| item.id == thread.id));
    assert_eq!(client.state().needs_count(), snapshot.needs_count());
    client.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_reconnect_replays_missed_thread_events() {
    let host = TestHost::new();
    let client = host.client().await;
    let folder = new_project_folder(&host, "reconnect-project");
    let project = add_project(&client, &folder).await;
    let thread = run_thread(&client, project.id.clone(), "reconnect-thread").await;
    let mut events = client.events();
    client.subscribe_thread(thread.id.clone(), None).unwrap();
    let _ = client
        .dispatch(Op::Thread(ThreadOp::Archive {
            id: thread.id.clone(),
        }))
        .await
        .unwrap();
    let archived = wait_event(&mut events, |event| {
        matches!(
            event,
            ClientEvent::ThreadEvent { thread_id, event }
                if thread_id == &thread.id && matches!(event.kind, kg_domain::EventKind::Archived)
        )
    })
    .await;
    let ClientEvent::ThreadEvent {
        event: archived, ..
    } = archived
    else {
        panic!("expected a thread event");
    };
    let last_seq = archived.seq;
    client.reconnect().unwrap();
    let _ = wait_event(&mut events, |event| {
        matches!(event, ClientEvent::Disconnected { .. })
    })
    .await;
    let _ = host
        .dispatch(Op::Thread(ThreadOp::Unarchive {
            id: thread.id.clone(),
        }))
        .await;
    let replayed = wait_event(&mut events, |event| {
        matches!(
            event,
            ClientEvent::ThreadEvent { thread_id, event }
                if thread_id == &thread.id && event.seq > last_seq
        )
    })
    .await;
    let ClientEvent::ThreadEvent {
        event: replayed, ..
    } = replayed
    else {
        panic!("expected a replayed thread event");
    };
    assert_eq!(replayed.seq, last_seq + 1);
    assert!(matches!(replayed.kind, kg_domain::EventKind::Unarchived));
    assert!(
        client
            .snapshot()
            .threads
            .iter()
            .find(|item| item.id == thread.id)
            .is_some_and(|item| item.archived_at.is_none())
    );
    client
        .dispatch(Op::Thread(ThreadOp::Archive {
            id: thread.id.clone(),
        }))
        .await
        .unwrap();
    let next = wait_event(&mut events, |event| {
        matches!(
            event,
            ClientEvent::ThreadEvent { thread_id, event }
                if thread_id == &thread.id && event.seq > last_seq + 1
        )
    })
    .await;
    let ClientEvent::ThreadEvent { event: next, .. } = next else {
        panic!("expected a live thread event");
    };
    assert_eq!(next.seq, last_seq + 2);
    assert!(matches!(next.kind, kg_domain::EventKind::Archived));
    client.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_terminal_grid_updates_reconstruct_host_grid() {
    let host = TestHost::new();
    let client = host.client().await;
    let folder = new_project_folder(&host, "grid-project");
    let project = add_project(&client, &folder).await;
    let thread = run_thread(&client, project.id.clone(), "grid-thread").await;
    let mut events = client.events();
    client
        .subscribe_terminal(thread.id.clone(), None)
        .await
        .unwrap();
    let first = wait_event(&mut events, |event| {
        matches!(
            event,
            ClientEvent::Terminal { thread_id, .. } if thread_id == &thread.id
        )
    })
    .await;
    let mut saw_full = matches!(first, ClientEvent::Terminal { full: true, .. });
    let mut saw_diff = matches!(first, ClientEvent::Terminal { full: false, .. });
    for step in 0..4 {
        let before = client
            .terminal_compact(&thread.id, None)
            .map_or(0, |grid| grid.meta.version);
        let text = format!("echo step-{step}\r");
        let _ = client
            .dispatch(Op::Thread(ThreadOp::Input {
                id: thread.id.clone(),
                terminal: None,
                text,
                attachments: Vec::new(),
            }))
            .await
            .unwrap();
        let event = wait_event(&mut events, |event| {
            matches!(
                event,
                ClientEvent::Terminal { thread_id, version, .. }
                    if thread_id == &thread.id && *version > before
            )
        })
        .await;
        if let ClientEvent::Terminal { version, full, .. } = event {
            assert!(version > before);
            if full {
                saw_full = true;
            } else {
                saw_diff = true;
            }
        }
        let expected = host.host_grid(&thread.id, None).unwrap();
        let actual = client.terminal_compact(&thread.id, None);
        if saw_full
            && saw_diff
            && actual.as_ref() == Some(&expected)
            && client.terminal_grid(&thread.id, None).is_some()
        {
            break;
        }
    }
    let snapshot = wait_snapshot(&client, |snapshot| {
        snapshot.threads.iter().any(|item| item.id == thread.id)
    })
    .await;
    assert!(snapshot.threads.iter().any(|item| item.id == thread.id));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        if let (Some(expected), Some(actual)) = (
            host.host_grid(&thread.id, None),
            client.terminal_compact(&thread.id, None),
        ) && expected == actual
        {
            assert_eq!(
                client.terminal_grid(&thread.id, None).unwrap(),
                host.host_grid_snapshot(&thread.id).unwrap()
            );
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "client grid never matched the host grid; full={saw_full} diff={saw_diff}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(saw_full, "no full grid update was observed");
    assert!(saw_diff, "no incremental grid diff was observed");
    client.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_signed_approval_receipts_verify_on_real_host() {
    let host = TestHost::new();
    let client = host.client().await;
    let mut events = client.events();
    let asked_handle = host.handle.clone();
    let asked = tokio::spawn(async move {
        asked_handle
            .ask_for_person_detail(
                None,
                None,
                "Deploy the build?".into(),
                None,
                Workspace::confirm_options("Deploy", kg_core::ConfirmRole::Primary),
            )
            .await
    });
    let pending = wait_event(&mut events, |event| {
        matches!(
            event,
            ClientEvent::Pending { pending }
                if pending.iter().any(|item| item.title == "Deploy the build?")
        )
    })
    .await;
    let ClientEvent::Pending { pending } = pending else {
        panic!("expected pending interactions");
    };
    let approval: PendingInteraction = pending
        .into_iter()
        .find(|item| item.title == "Deploy the build?")
        .unwrap();
    let fields = BTreeMap::from([("answer".to_string(), json!("yes"))]);
    let tampered_fields = BTreeMap::from([("answer".to_string(), json!("no"))]);
    let target = AnswerTarget::Standalone {
        interaction_id: approval.id.clone(),
    };
    let receipt = client
        .approval_receipt(&approval.id.0, "Deploy the build?", "approve", &fields)
        .unwrap();
    let rejected = client
        .answer_with_receipt(target.clone(), "approve", tampered_fields, receipt.clone())
        .await
        .unwrap_err();
    assert!(
        matches!(host_error(rejected), OpError::Invalid(message) if message.contains("fields")),
        "tampered fields were not rejected"
    );
    let receipt = client
        .approval_receipt(&approval.id.0, "A different prompt", "approve", &fields)
        .unwrap();
    let rejected = client
        .answer_with_receipt(target.clone(), "approve", fields.clone(), receipt)
        .await
        .unwrap_err();
    assert!(
        matches!(host_error(rejected), OpError::Invalid(message) if message.contains("prompt")),
        "tampered prompt was not rejected"
    );
    let pending_snapshot = client.snapshot();
    assert!(
        pending_snapshot
            .pending
            .iter()
            .any(|item| item.id == approval.id)
    );
    let accepted = client.answer(target, "approve", fields).await.unwrap();
    assert_eq!(accepted, OpResult::Done);
    assert_eq!(asked.await.unwrap().unwrap(), "approve");
    let _ = wait_snapshot(&client, |snapshot| snapshot.pending.is_empty()).await;
    client.close();
}
