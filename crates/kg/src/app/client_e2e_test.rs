use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use kg_client::{
    Client, ClientError, ClientEvent, EventStream, HostSnapshot, NoiseConfig, ReceiptScope,
};
use kg_core::{Runtime, Workspace, WorkspaceHandle};
use kg_domain::{
    EnvironmentSpec, Link, Op, OpError, OpResult, PendingInteraction, PreferenceOp, Project,
    ProjectId, ProjectOp, Run, Thread, ThreadId, ThreadOp,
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
        let key = SigningKeypair::generate();
        let seed = *key.seed();
        let device_id = key.verifying_key().device_id();
        let payload =
            kg_protocol::redeem_payload(&[2; 32], &challenge.ticket, &device_id, "client");
        let signature =
            kg_domain::hex::encode(&key.sign(kg_protocol::Domain::PairRedeem, &payload));
        auth.redeem_pairing(
            &challenge.ticket,
            &device_id.to_string(),
            "client",
            &[2; 32],
            &signature,
        )
        .unwrap();
        auth.confirm_pending(&challenge.code).unwrap();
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

fn shell_run(project_id: ProjectId, title: &str) -> Run {
    Run {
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
    }
}

async fn run_thread(client: &Client, project_id: ProjectId, title: &str) -> Thread {
    let result = client
        .dispatch(Op::Thread(ThreadOp::Run(Box::new(shell_run(
            project_id, title,
        )))))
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
) -> Arc<HostSnapshot> {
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
        .approval_receipt(
            &approval.id.0,
            "Deploy the build?",
            "approve",
            &fields,
            ReceiptScope {
                action: "answer",
                thread_id: None,
                detail: approval.detail.as_ref(),
            },
        )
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
        .approval_receipt(
            &approval.id.0,
            "A different prompt",
            "approve",
            &fields,
            ReceiptScope {
                action: "answer",
                thread_id: None,
                detail: approval.detail.as_ref(),
            },
        )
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

async fn ui_wait(
    cx: &mut gpui::TestAppContext,
    what: &str,
    mut check: impl FnMut(&mut gpui::TestAppContext) -> bool,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn dispatch_ui(cx: &mut gpui::TestAppContext, op: Op) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| kg_ui::HostClient::global(cx).dispatch(op, cx));
    cx.foreground_executor().block_test(task)
}

fn mount_remote_desktop(client: &Client, data_dir: &Path, alias: &str) -> gpui::TestAppContext {
    let cx = gpui::TestAppContext::single();
    cx.executor().allow_parking();
    let opened = cx.update(|cx| {
        kg_kit::init(cx);
        kg_ui::set_presentation(cx, kg_ui::Presentation::Offscreen);
        kg_ui::HostClient::install_remote(
            cx,
            client.clone(),
            data_dir.to_path_buf(),
            alias.to_owned(),
        );
        kg_ui::init(cx);
        kg_ui::open_window(cx)
    });
    cx.foreground_executor()
        .block_test(opened)
        .expect("the desktop window opens");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    cx
}

async fn create_remote_thread(
    cx: &mut gpui::TestAppContext,
    host: &TestHost,
) -> (ProjectId, ThreadId) {
    let folder = new_project_folder(host, "remote-ui");
    let OpResult::Project(project) =
        dispatch_ui(cx, Op::Project(ProjectOp::Add { path: folder })).expect("project added")
    else {
        panic!("expected a project");
    };
    let run = shell_run(project.id.clone(), "Remote window thread");
    let OpResult::Thread(thread) =
        dispatch_ui(cx, Op::Thread(ThreadOp::Run(Box::new(run)))).expect("thread started")
    else {
        panic!("expected a thread");
    };
    ui_wait(cx, "the project and thread rows", |cx| {
        let elements = cx.update(kg_ui::testing::elements);
        let has = |needle: &str, text: &str| {
            elements.iter().any(|element| {
                element.id.contains(needle)
                    && (element.label.as_deref() == Some(text)
                        || element.value.as_deref() == Some(text))
            })
        };
        has(&format!("thread-{}", thread.id.0), "Remote window thread")
            && elements
                .iter()
                .any(|element| element.id.contains(&format!("project-{}", project.id.0)))
    })
    .await;
    ui_wait(cx, "the thread's terminal view", |cx| {
        cx.update(|cx| kg_ui::testing::click(cx, &format!("thread-{}", thread.id.0)))
            .is_ok()
            && cx.update(|cx| kg_ui::testing::terminal_text(cx)).is_some()
    })
    .await;
    (project.id, thread.id)
}

async fn send_and_wait(
    cx: &mut gpui::TestAppContext,
    thread: &ThreadId,
    message: &str,
    shown: &str,
) {
    let result = dispatch_ui(
        cx,
        Op::Thread(ThreadOp::Send {
            id: thread.clone(),
            text: Some(message.into()),
            file: None,
        }),
    );
    assert_eq!(
        result.unwrap_or_else(|error| panic!("message sent {message}: {error}")),
        OpResult::Done
    );
    ui_wait(cx, "streamed terminal grid text", |cx| {
        cx.update(|cx| kg_ui::testing::terminal_text(cx))
            .is_some_and(|text| text.contains(shown))
    })
    .await;
}

async fn approve_remote_action(cx: &mut gpui::TestAppContext, host: &TestHost) {
    let asked_handle = host.handle.clone();
    let asked = tokio::spawn(async move {
        asked_handle
            .ask_for_person_detail(
                None,
                None,
                "Deploy the remote desk?".into(),
                None,
                Workspace::confirm_options("Deploy", kg_core::ConfirmRole::Primary),
            )
            .await
    });
    ui_wait(cx, "the approval card", |cx| {
        let client = cx.update(|cx| kg_ui::HostClient::global(cx));
        let approvals = cx.update(|cx| client.approvals(cx));
        !approvals.is_empty()
            && cx.update(kg_ui::testing::elements).iter().any(|element| {
                element.label.as_deref() == Some("Deploy the remote desk?")
                    || element.value.as_deref() == Some("Deploy the remote desk?")
            })
    })
    .await;
    let approval = cx.update(|cx| {
        kg_ui::HostClient::global(cx)
            .approvals(cx)
            .into_iter()
            .next()
            .expect("approval waiting")
    });
    let button = format!("answer-{}-approve", approval.id.0);
    ui_wait(cx, "the rendered approval button", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains(&button))
    })
    .await;
    cx.update(|cx| kg_ui::testing::click(cx, &button))
        .expect("the rendered approval button is clicked");
    cx.run_until_parked();
    assert_eq!(asked.await.unwrap().unwrap(), "approve");
    ui_wait(cx, "the approval cleared", |cx| {
        let client = cx.update(|cx| kg_ui::HostClient::global(cx));
        cx.update(|cx| client.approvals(cx).is_empty())
    })
    .await;
}

async fn reconnect_and_verify(
    cx: &mut gpui::TestAppContext,
    control: &Client,
    host: &TestHost,
    thread: &ThreadId,
) {
    let mut stream = control.events();
    control.reconnect().unwrap();
    let _ = wait_event(&mut stream, |event| {
        matches!(event, ClientEvent::Disconnected { .. })
    })
    .await;
    let _ = host
        .dispatch(Op::Thread(ThreadOp::Rename {
            id: thread.clone(),
            title: "Reconnected thread".into(),
        }))
        .await;
    let _ = wait_event(&mut stream, |event| {
        matches!(event, ClientEvent::Connected { .. })
    })
    .await;
    wait_snapshot(control, |snapshot| {
        snapshot
            .thread(thread)
            .is_some_and(|thread| thread.title == "Reconnected thread")
    })
    .await;
    ui_wait(cx, "the reconnected sidebar row", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains(&format!("thread-{}", thread.0))
                && (element.label.as_deref() == Some("Reconnected thread")
                    || element.value.as_deref() == Some("Reconnected thread"))
        })
    })
    .await;
    send_and_wait(cx, thread, "echo after-reconnect", "after-reconnect").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_gpui_remote_quit_and_device_local_preferences_stay_client_local() {
    let host = TestHost::new();
    let client = host.client().await;
    let control = client.clone();
    let ui_data = tempfile::tempdir().unwrap();
    let mut cx = mount_remote_desktop(&client, ui_data.path(), "build-server");
    assert!(
        cx.update(|cx| kg_ui::HostClient::global(cx).data_dir(cx))
            .is_none()
    );
    let set = dispatch_ui(
        &mut cx,
        Op::Preference(PreferenceOp::Set {
            key: kg_domain::prefs::FONT_UI.into(),
            value: json!("Menlo"),
        }),
    )
    .expect("device-local preference stored on the client");
    assert_eq!(set, OpResult::Setting(json!("Menlo")));
    assert_eq!(
        host.handle
            .dispatch(Op::Preference(PreferenceOp::Get {
                key: kg_domain::prefs::FONT_UI.into(),
            }))
            .await
            .unwrap(),
        OpResult::Setting(json!(null))
    );
    let folder = new_project_folder(&host, "remote-quit");
    let OpResult::Project(project) = host
        .handle
        .dispatch(Op::Project(ProjectOp::Add { path: folder }))
        .await
        .unwrap()
    else {
        panic!("expected a project");
    };
    let run = shell_run(project.id.clone(), "Remote quit thread");
    let OpResult::Thread(_thread) = host
        .handle
        .dispatch(Op::Thread(ThreadOp::Run(Box::new(run))))
        .await
        .unwrap()
    else {
        panic!("expected a thread");
    };
    ui_wait(&mut cx, "the running host thread in the snapshot", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element
                .label
                .as_deref()
                .is_some_and(|label| label.contains("Remote quit thread"))
                || element
                    .value
                    .as_deref()
                    .is_some_and(|value| value.contains("Remote quit thread"))
        })
    })
    .await;
    assert_eq!(
        cx.update(|cx| kg_ui::HostClient::global(cx).running_programs(cx)),
        0
    );
    let window = cx.update(|cx| cx.windows()[0]);
    let chord = if cfg!(target_os = "macos") {
        "cmd-q"
    } else {
        "ctrl-shift-q"
    };
    cx.simulate_keystrokes(window, chord);
    ui_wait(&mut cx, "the remote window closes on quit", |cx| {
        cx.update(|cx| cx.windows().is_empty())
    })
    .await;
    assert!(
        host.handle
            .read(|workspace, _| workspace.running_programs())
            .unwrap()
            > 0
    );
    control.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_gpui_mounts_remote_host_over_noise_ik() {
    let host = TestHost::new();
    let client = host.client().await;
    let control = client.clone();
    let ui_data = tempfile::tempdir().unwrap();
    let mut cx = mount_remote_desktop(&client, ui_data.path(), "build-server");
    let (_project, thread) = create_remote_thread(&mut cx, &host).await;
    ui_wait(&mut cx, "the remote grid", |cx| {
        cx.update(|cx| {
            kg_ui::HostClient::global(cx)
                .grid(&thread, None, cx)
                .is_some()
        })
    })
    .await;
    let first_grid = cx.update(|cx| {
        kg_ui::HostClient::global(cx)
            .grid(&thread, None, cx)
            .expect("remote grid")
    });
    let second_grid = cx.update(|cx| {
        kg_ui::HostClient::global(cx)
            .grid(&thread, None, cx)
            .expect("remote grid")
    });
    assert!(Arc::ptr_eq(&first_grid, &second_grid));
    send_and_wait(&mut cx, &thread, "echo remote-e2e", "remote-e2e").await;
    approve_remote_action(&mut cx, &host).await;
    reconnect_and_verify(&mut cx, &control, &host, &thread).await;
    control.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_gpui_remote_window_shows_alias_badge_and_connection_banner() {
    let host = TestHost::new();
    let client = host.client().await;
    let control = client.clone();
    let ui_data = tempfile::tempdir().unwrap();
    let mut cx = mount_remote_desktop(&client, ui_data.path(), "build-server");
    ui_wait(&mut cx, "the remote host alias badge", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains("remote-host-badge")
                && (element
                    .label
                    .as_deref()
                    .is_some_and(|label| label.contains("build-server"))
                    || element.value.as_deref() == Some("build-server"))
        })
    })
    .await;
    control.suspend().unwrap();
    ui_wait(&mut cx, "the disconnected banner", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains("remote-connection-banner")
                && element.visible
                && element.value.as_deref() == Some("Disconnected from build-server")
        })
    })
    .await;
    assert!(
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains("remote-reconnect"))
    );
    cx.update(|cx| kg_ui::testing::click(cx, "remote-reconnect"))
        .expect("the reconnect action");
    ui_wait(&mut cx, "the reconnecting banner", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains("remote-connection-banner")
                && element.value.as_deref() == Some("Reconnecting to build-server…")
        })
    })
    .await;
    ui_wait(&mut cx, "the reconnected window", |cx| {
        cx.update(|cx| kg_ui::HostClient::global(cx).connection_state())
            == Some(kg_client::ConnectionState::Connected)
            && !cx
                .update(kg_ui::testing::elements)
                .iter()
                .any(|element| element.id.contains("remote-connection-banner") && element.visible)
    })
    .await;
    control.close();
}

async fn add_remote_project_through_dialog(
    cx: &mut gpui::TestAppContext,
    name: &str,
    path_text: &str,
) {
    ui_wait(cx, "the sidebar add project row", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id == "Name(\"add-project\")" && element.visible)
    })
    .await;
    cx.update(|cx| kg_ui::testing::click(cx, "add-project"))
        .expect("the add project row");
    ui_wait(cx, "the remote path dialog", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains("remote-project-path"))
    })
    .await;
    assert!(
        !cx.did_prompt_for_paths(),
        "a remote window must not open the local folder picker"
    );
    cx.update(|cx| kg_ui::testing::click(cx, "remote-project-path"))
        .expect("the host path field");
    let window = cx.update(|cx| cx.windows()[0]);
    cx.simulate_input(window, path_text);
    cx.run_until_parked();
    ui_wait(cx, "the add project confirmation", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains("remote-project-confirm") && element.disabled == Some(false)
        })
    })
    .await;
    cx.update(|cx| kg_ui::testing::click(cx, "remote-project-confirm"))
        .expect("the add project action");
    ui_wait(cx, "the project added on the host", |cx| {
        let elements = cx.update(kg_ui::testing::elements);
        let listed = elements.iter().any(|element| {
            element
                .label
                .as_deref()
                .is_some_and(|label| label.contains(name))
                || element.value.as_deref() == Some(name)
        });
        let modal_closed = !elements
            .iter()
            .any(|element| element.id.contains("modal-card") && element.visible);
        listed && modal_closed
    })
    .await;
}

async fn assert_remote_local_surfaces_hidden(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| kg_ui::testing::click(cx, "settings-door"))
        .expect("the settings door");
    ui_wait(cx, "settings", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains("settings-page"))
    })
    .await;
    cx.update(|cx| kg_ui::testing::click(cx, "settings-section-installed"))
        .expect("the plugins section");
    ui_wait(cx, "the remote plugins note", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains("setting-row-remote-plugins"))
    })
    .await;
    let elements = cx.update(kg_ui::testing::elements);
    let note = elements
        .iter()
        .find(|element| element.id.contains("setting-row-remote-plugins-note"))
        .and_then(|element| element.label.as_deref())
        .unwrap_or_default();
    assert!(note.contains("VSCodium"), "{note}");
    assert!(
        !elements
            .iter()
            .any(|element| element.id.contains("plugin-install-open")),
        "remote settings hide the local plugin install surface"
    );
    cx.update(|cx| kg_ui::testing::click(cx, "settings-section-appearance"))
        .expect("the appearance section");
    ui_wait(cx, "the remote appearance controls", |cx| {
        cx.update(kg_ui::testing::elements)
            .iter()
            .any(|element| element.id.contains("layout-folder"))
    })
    .await;
    let elements = cx.update(kg_ui::testing::elements);
    for id in ["layout-folder", "theme-folder"] {
        let wanted = format!("Name(\"{id}\")");
        let element = elements
            .iter()
            .find(|element| element.id == wanted)
            .unwrap_or_else(|| panic!("{id} is present"));
        assert_eq!(
            element.disabled,
            Some(true),
            "{id} is disabled on a remote window"
        );
        assert!(
            element
                .hint
                .as_deref()
                .is_some_and(|hint| hint.contains("host")),
            "{id}'s reason says why: {:?}",
            element.hint
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_gpui_remote_add_project_uses_host_path_dialog_and_hides_local_surfaces() {
    let host = TestHost::new();
    let client = host.client().await;
    let control = client.clone();
    let ui_data = tempfile::tempdir().unwrap();
    let mut cx = mount_remote_desktop(&client, ui_data.path(), "build-server");
    let folder = new_project_folder(&host, "remote-dialog-project");
    let path_text = folder.to_string_lossy().into_owned();
    add_remote_project_through_dialog(&mut cx, "remote-dialog-project", &path_text).await;
    assert!(!cx.did_prompt_for_paths());
    let listed = host
        .handle
        .read(|workspace, _| workspace.snapshot())
        .unwrap()
        .projects
        .iter()
        .any(|project| project.name == "remote-dialog-project");
    assert!(listed, "the folder became a project on the host");
    assert_remote_local_surfaces_hidden(&mut cx).await;
    control.close();
}

fn acp_run(project_id: ProjectId, program: String) -> Run {
    Run {
        program,
        link: Link::Acp,
        ..shell_run(project_id, "Remote ACP thread")
    }
}

async fn open_remote_acp_chat(
    cx: &mut gpui::TestAppContext,
    host: &TestHost,
) -> (ProjectId, ThreadId) {
    let folder = new_project_folder(host, "remote-acp");
    std::fs::write(folder.join(".kagan-fake-acp"), "").unwrap();
    let OpResult::Project(project) =
        dispatch_ui(cx, Op::Project(ProjectOp::Add { path: folder })).expect("project added")
    else {
        panic!("expected a project");
    };
    let agent_dir = host.dir.path().join("fake-agent");
    std::fs::create_dir_all(&agent_dir).unwrap();
    let agent_program = agent_dir.join(if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    });
    if std::fs::hard_link(std::env::current_exe().unwrap(), &agent_program).is_err() {
        std::fs::copy(std::env::current_exe().unwrap(), &agent_program).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&agent_program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let program = format!(
        "\"{}\" -q --exact app::tests::client_e2e::acp_fake_agent --nocapture",
        agent_program.display()
    );
    let OpResult::Thread(thread) = dispatch_ui(
        cx,
        Op::Thread(ThreadOp::Run(Box::new(acp_run(
            project.id.clone(),
            program,
        )))),
    )
    .expect("ACP thread started") else {
        panic!("expected a thread");
    };
    ui_wait(cx, "the ACP thread row", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element.id.contains(&format!("thread-{}", thread.id.0))
                && (element.label.as_deref() == Some("Remote ACP thread")
                    || element.value.as_deref() == Some("Remote ACP thread"))
        })
    })
    .await;
    ui_wait(cx, "the thread's chat view", |cx| {
        cx.update(|cx| kg_ui::testing::click(cx, &format!("thread-{}", thread.id.0)))
            .is_ok()
            && cx
                .update(kg_ui::testing::elements)
                .iter()
                .any(|element| element.id.contains("chat-prompt"))
    })
    .await;
    (project.id, thread.id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_gpui_streams_remote_acp_chat_and_approves() {
    let host = TestHost::new();
    let client = host.client().await;
    let control = client.clone();
    let ui_data = tempfile::tempdir().unwrap();
    let mut cx = mount_remote_desktop(&client, ui_data.path(), "build-server");
    let (_project, thread) = open_remote_acp_chat(&mut cx, &host).await;
    let sent = control
        .dispatch(Op::Thread(ThreadOp::Send {
            id: thread.clone(),
            text: Some("hello remote agent".into()),
            file: None,
        }))
        .await
        .unwrap();
    assert_eq!(sent, OpResult::Done);
    ui_wait(&mut cx, "the streamed ACP reply in the chat", |cx| {
        cx.update(kg_ui::testing::elements).iter().any(|element| {
            element
                .label
                .as_deref()
                .is_some_and(|label| label.contains("remote ACP reply"))
                || element
                    .value
                    .as_deref()
                    .is_some_and(|value| value.contains("remote ACP reply"))
        })
    })
    .await;
    approve_remote_action(&mut cx, &host).await;
    control.close();
}

#[test]
fn acp_fake_agent() {
    use std::io::{BufRead as _, Write as _};
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    if !cwd.join(".kagan-fake-acp").is_file() {
        return;
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let send = |out: &mut std::io::Stdout, value: &serde_json::Value| {
        let _ = writeln!(out, "{value}");
        let _ = out.flush();
    };
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let id = message["id"].clone();
        if id.is_null() {
            continue;
        }
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => send(
                &mut out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": 1,
                        "agentCapabilities": { "loadSession": false }
                    }
                }),
            ),
            "session/new" => send(
                &mut out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "sessionId": "ses_remote_e2e" }
                }),
            ),
            "session/prompt" => {
                send(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": "ses_remote_e2e",
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "remote ACP reply" }
                            }
                        }
                    }),
                );
                send(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "stopReason": "end_turn" }
                    }),
                );
            }
            "session/set_config_option" => send(
                &mut out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "configOptions": [] }
                }),
            ),
            "session/set_mode" => send(
                &mut out,
                &json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            ),
            method => send(
                &mut out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("no {method}") }
                }),
            ),
        }
    }
}
