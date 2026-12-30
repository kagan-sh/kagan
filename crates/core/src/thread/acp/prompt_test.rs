use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use kg_domain::{
    EventKind, Op, OpResult, Project, ProjectId, ProjectKind, Role, Run, ThreadId, ThreadOp,
    ThreadStatus,
};
use serde_json::{Value, json};

use crate::tests::test_support::{TestAppContext, gpui, kg_test};
use crate::workspace::test_support::TestWorkspace;
use crate::{Workspace, WorkspaceHandle};

struct Agent {
    _dir: tempfile::TempDir,
    program: PathBuf,
}

impl Agent {
    fn new(sessions: &[&str], turns: &[Value]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sessions"), sessions.join("\n") + "\n").unwrap();
        let turns: Vec<String> = turns
            .iter()
            .map(Value::to_string)
            .map(|line| line + "\n")
            .collect();
        std::fs::write(dir.path().join("turns.ndjson"), turns.concat()).unwrap();
        let program = dir.path().join(if cfg!(windows) {
            "opencode.exe"
        } else {
            "opencode"
        });
        if std::fs::hard_link(std::env::current_exe().unwrap(), &program).is_err() {
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { _dir: dir, program }
    }

    fn program(&self) -> String {
        format!(
            "\"{}\" -q --exact tests::acp::fake_agent --nocapture",
            self.program.display()
        )
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    workspace: TestWorkspace,
    project: ProjectId,
}

impl Fixture {
    async fn new(cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project = ProjectId("project".into());
        let folder = dir.path().join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
        store
            .put_project(&Project {
                id: project.clone(),
                kind: ProjectKind::Standard,
                name: "Project".into(),
                path: dunce::canonicalize(&folder).unwrap(),
                git_remote_url: None,
                sort: 0,
                program: None,
            })
            .unwrap();
        drop(store);
        let runtime = crate::test_runtime!(
            gpui,
            cx.background_executor.clone(),
            cx.foreground_executor.to_send()
        );
        let home = dir.path().to_path_buf();
        let opened = crate::workspace::test_support::open_test(
            dir.path().into(),
            std::env::current_exe().unwrap(),
            Some("/tmp/kagan-test-prompt.sock".into()),
            runtime,
            move |workspace| {
                workspace
                    .homes
                    .insert("CLAUDE_CONFIG_DIR", home.join("claude"));
                workspace
                    .homes
                    .insert("CODEX_HOME", home.join("codex-home"));
                workspace
                    .homes
                    .insert("KIMI_CODE_HOME", home.join("kimi-home"));
            },
        );
        let workspace = opened.await.unwrap();
        Self {
            dir,
            workspace,
            project,
        }
    }

    fn handle(&self) -> WorkspaceHandle {
        self.workspace.handle()
    }

    fn sqlite(&self) -> PathBuf {
        self.dir.path().join("kagan.sqlite3")
    }
}

async fn dispatch(op: Op, cx: &mut TestAppContext) -> crate::host::database::Result<OpResult> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    task.await
}

fn acp_run(project: &ProjectId, program: &str) -> Run {
    serde_json::from_value(json!({
        "projectId": project,
        "program": program,
        "link": "acp",
        "environment": { "kind": "project-default" },
    }))
    .unwrap()
}

async fn start_acp(fixture: &Fixture, agent: &Agent, cx: &mut TestAppContext) -> ThreadId {
    let OpResult::Thread(thread) = dispatch(
        Op::Thread(ThreadOp::Run(Box::new(acp_run(
            &fixture.project,
            &agent.program(),
        )))),
        cx,
    )
    .await
    .unwrap() else {
        panic!("expected a thread");
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if fixture
            .handle()
            .read_thread(&thread.id, |thread| thread.record.status)
            .is_ok_and(|status| status == ThreadStatus::Active)
        {
            return thread.id;
        }
        assert!(
            Instant::now() < deadline,
            "the ACP thread never became active"
        );
        cx.executor().advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(5));
    }
}

async fn send(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
) -> crate::host::database::Result<OpResult> {
    handle
        .dispatch(Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some(text.into()),
            file: None,
        }))
        .await
}

async fn send_if_idle(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    queue_if_busy: bool,
) -> crate::host::database::Result<OpResult> {
    handle
        .dispatch(Op::Thread(ThreadOp::SendIfIdle {
            id: id.clone(),
            text: text.into(),
            queue_if_busy,
        }))
        .await
}

fn events(store: &kg_store::Store, id: &ThreadId) -> Vec<kg_domain::Event> {
    store
        .events(
            id,
            kg_store::SeqRange::ALL,
            None,
            kg_domain::Order::Asc,
            None,
        )
        .unwrap()
}

fn user_messages(store: &kg_store::Store, id: &ThreadId) -> Vec<String> {
    events(store, id)
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Message {
                role: Role::User,
                text,
                ..
            } => Some(text),
            _ => None,
        })
        .collect()
}
fn set_hold(
    handle: &WorkspaceHandle,
    which: crate::workspace::Hold,
) -> (async_channel::Sender<()>, async_channel::Receiver<()>) {
    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _| {
            workspace.holds.insert(which, held);
            workspace.hold_reached.insert(which, reached);
        })
        .unwrap();
    (release, entered)
}

fn drop_hold(handle: &WorkspaceHandle, which: crate::workspace::Hold) {
    let _ = handle.update(|workspace, _| {
        workspace.holds.remove(&which);
        workspace.hold_reached.remove(&which);
    });
}

fn wait_entered(cx: &mut TestAppContext, entered: &async_channel::Receiver<()>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if entered.try_recv().is_ok() {
            return;
        }
        assert!(Instant::now() < deadline, "the hold was never reached");
        cx.executor().advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[kg_test]
async fn a_database_error_rolls_back_the_prompt_busy_flag(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_rollback"],
        &[json!({"chunks": ["ok"], "stopReason": "end_turn"})],
    );
    let id = start_acp(&fixture, &agent, cx).await;
    kg_store::Store::open(fixture.sqlite())
        .unwrap()
        .test_execute_batch(
            "CREATE TRIGGER refuse_message BEFORE INSERT ON events
             WHEN json_extract(NEW.kind, '$.type') = 'message'
             BEGIN SELECT RAISE(ABORT, 'event write failed'); END;",
        )
        .unwrap();
    let failed = send(&fixture.handle(), &id, "refused").await;
    assert!(failed.is_err(), "the message write should fail: {failed:?}");
    assert!(
        !fixture
            .handle()
            .read_thread(&id, |thread| thread.busy || thread.turn.open())
            .unwrap(),
        "a DB error left the thread busy"
    );
    kg_store::Store::open(fixture.sqlite())
        .unwrap()
        .test_execute_batch("DROP TRIGGER refuse_message;")
        .unwrap();
    let result = send(&fixture.handle(), &id, "after error").await;
    assert_eq!(result.unwrap(), OpResult::Done);
    let store = kg_store::Store::open(fixture.sqlite()).unwrap();
    assert_eq!(user_messages(&store, &id), ["after error"]);
    let _ = dispatch(Op::Thread(ThreadOp::Stop { id }), cx).await;
}

#[kg_test]
async fn concurrent_sends_serialize_so_only_one_turn_opens(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_toctou"], &[json!({"chunks": [], "hold": true})]);
    let id = start_acp(&fixture, &agent, cx).await;
    let (release, entered) = set_hold(&fixture.handle(), crate::workspace::Hold::Prompt);
    let first = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Send {
                id: id.clone(),
                text: Some("one".into()),
                file: None,
            }),
            cx,
        )
    });
    let second = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Send {
                id: id.clone(),
                text: Some("two".into()),
                file: None,
            }),
            cx,
        )
    });
    let (one, two) = cx.foreground_executor().block_test(async {
        let sender = release.clone();
        entered.recv().await.unwrap();
        sender.try_send(()).ok();
        sender.try_send(()).ok();
        futures::join!(first, second)
    });
    drop_hold(&fixture.handle(), crate::workspace::Hold::Prompt);
    assert_eq!(one.unwrap(), OpResult::Done);
    assert!(two.is_ok(), "the second send should queue: {two:?}");
    let handle = fixture.handle();
    let store = kg_store::Store::open(fixture.sqlite()).unwrap();
    assert_eq!(
        user_messages(&store, &id),
        ["one"],
        "both sends opened turns"
    );
    assert_eq!(
        handle
            .read(|workspace, _| workspace.queued(&id).len())
            .unwrap(),
        1,
        "the second message did not queue"
    );
    let _ = dispatch(Op::Thread(ThreadOp::Stop { id }), cx).await;
}

#[kg_test]
async fn send_if_idle_sends_when_idle_and_queues_or_refuses_when_busy(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_if_idle"], &[json!({"chunks": [], "hold": true})]);
    let id = start_acp(&fixture, &agent, cx).await;
    let handle = fixture.handle();
    assert_eq!(
        send_if_idle(&handle, &id, "one", false).await.unwrap(),
        OpResult::SendIfIdle {
            sent: true,
            queued: false,
            reason: None,
        }
    );
    assert_eq!(
        send_if_idle(&handle, &id, "two", false).await.unwrap(),
        OpResult::SendIfIdle {
            sent: false,
            queued: false,
            reason: Some("busy".into()),
        }
    );
    assert_eq!(
        send_if_idle(&handle, &id, "three", true).await.unwrap(),
        OpResult::SendIfIdle {
            sent: false,
            queued: true,
            reason: None,
        }
    );
    let store = kg_store::Store::open(fixture.sqlite()).unwrap();
    assert_eq!(user_messages(&store, &id), ["one"]);
    assert_eq!(
        handle
            .read(|workspace, _| workspace.queued(&id).to_vec())
            .unwrap()
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>(),
        ["three"]
    );
    let persisted = store.queued_messages().unwrap();
    let saved = persisted
        .iter()
        .filter(|(thread, _)| thread == &id)
        .map(|(_, row)| row.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(saved, ["three"]);
    let _ = dispatch(Op::Thread(ThreadOp::Stop { id }), cx).await;
}

#[kg_test]
async fn concurrent_send_if_idle_calls_leave_one_sent_and_one_queued(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_if_idle_race"],
        &[json!({"chunks": [], "hold": true})],
    );
    let id = start_acp(&fixture, &agent, cx).await;
    let (release, entered) = set_hold(&fixture.handle(), crate::workspace::Hold::Prompt);
    let first = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::SendIfIdle {
                id: id.clone(),
                text: "one".into(),
                queue_if_busy: true,
            }),
            cx,
        )
    });
    let second = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::SendIfIdle {
                id: id.clone(),
                text: "two".into(),
                queue_if_busy: true,
            }),
            cx,
        )
    });
    let (one, two) = cx.foreground_executor().block_test(async {
        entered.recv().await.unwrap();
        release.try_send(()).ok();
        release.try_send(()).ok();
        futures::join!(first, second)
    });
    drop_hold(&fixture.handle(), crate::workspace::Hold::Prompt);
    let mut results = vec![one.unwrap(), two.unwrap()];
    let sent = results
        .iter()
        .filter(|result| matches!(result, OpResult::SendIfIdle { sent: true, .. }))
        .count();
    let queued = results
        .iter()
        .filter(|result| matches!(result, OpResult::SendIfIdle { queued: true, .. }))
        .count();
    assert_eq!((sent, queued), (1, 1), "{results:?}");
    results.sort_by_key(|result| matches!(result, OpResult::SendIfIdle { sent: true, .. }));
    let handle = fixture.handle();
    let store = kg_store::Store::open(fixture.sqlite()).unwrap();
    assert_eq!(user_messages(&store, &id).len(), 1);
    assert_eq!(
        handle
            .read(|workspace, _| workspace.queued(&id).len())
            .unwrap(),
        1
    );
    let _ = dispatch(Op::Thread(ThreadOp::Stop { id }), cx).await;
}

#[kg_test]
async fn stop_waits_for_an_in_flight_non_chunk_write(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_flush_nonchunk"],
        &[json!({
            "updates": [{
                "sessionUpdate": "tool_call",
                "toolCallId": "call_1",
                "title": "Run the tests",
                "kind": "execute",
                "status": "in_progress"
            }],
            "hold": true
        })],
    );
    let id = start_acp(&fixture, &agent, cx).await;
    let (release, entered) = set_hold(&fixture.handle(), crate::workspace::Hold::EventSaved);
    let sending = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Send {
                id: id.clone(),
                text: Some("go".into()),
                file: None,
            }),
            cx,
        )
    });
    wait_entered(cx, &entered);
    release.try_send(()).ok();
    wait_entered(cx, &entered);
    let stopping =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: id.clone() }), cx));
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !stopping.is_ready(),
        "stop finished before the in-flight SQLite write settled"
    );
    drop_hold(&fixture.handle(), crate::workspace::Hold::EventSaved);
    release.try_send(()).ok();
    drive_task(&sending, cx);
    assert!(sending.await.is_ok());
    drive_task(&stopping, cx);
    let result = stopping.await;
    assert!(result.is_ok(), "{result:?}");
}

fn drive_task<T>(task: &crate::RuntimeTask<T>, cx: &mut TestAppContext) {
    for _ in 0..400 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if task.is_ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the task never settled");
}
