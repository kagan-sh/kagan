use std::path::Path;

use super::kg_core::Workspace;
use super::kg_core::test_support::TestAppContext;
use kg_domain::*;

use super::common::{Fixture, Result, git_in, op, op_value, program, wait_for_status};

pub(crate) async fn wake_shown(id: &ThreadId, cx: &mut TestAppContext) -> Result<()> {
    cx.update(|cx| Workspace::wake_shown(id, cx)).await
}

pub(crate) async fn events(id: &ThreadId, cx: &mut TestAppContext) -> Vec<Event> {
    let OpResult::Events(events) = op(
        Op::Thread(ThreadOp::Events {
            id: id.clone(),
            after_seq: None,
            before_seq: None,
            limit: None,
            order: None,
            kind: None,
            all: false,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!()
    };
    events
}

pub(crate) fn empty_repo(path: &Path) {
    git_in(path, &["init"]);
    git_in(
        path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "--allow-empty",
            "-m",
            "Initial",
        ],
    );
}

pub(crate) fn personal_run(fixture: &Fixture, title: &str, environment: EnvironmentSpec) -> Op {
    Op::Thread(ThreadOp::Run(Box::new(Run {
        link: kg_domain::Link::Terminal,
        project_id: fixture.project.clone(),
        program: program().into(),
        title: Some(title.into()),
        environment,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    })))
}

pub(crate) async fn environment_of(id: &EnvironmentId, cx: &mut TestAppContext) -> Environment {
    let OpResult::Environment(environment) =
        op(Op::Environment(EnvironmentOp::Get { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("environment")
    };
    environment
}

pub(crate) fn pending_delete(cx: &mut TestAppContext) -> (PendingInteractionId, String) {
    cx.read(|cx| {
        let workspace = Workspace::global(cx);
        let read = workspace.read(cx);
        let approval = read.approvals().next().unwrap();
        (approval.id.clone(), approval.title.clone())
    })
}

pub(crate) fn dispatch_delete(
    id: &ThreadId,
    cx: &mut TestAppContext,
) -> super::kg_core::RuntimeTask<Result<OpResult>> {
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Delete {
                id: id.clone(),
                approval_thread_id: None,
            }),
            cx,
        )
    })
}

pub(crate) async fn expect_threads(operation: Op, cx: &mut TestAppContext) -> Vec<Thread> {
    let OpResult::Threads(threads) = op_value(operation, cx).await else {
        panic!("threads")
    };
    threads
}

pub(crate) async fn expect_project(operation: Op, cx: &mut TestAppContext) -> Project {
    let OpResult::Project(project) = op_value(operation, cx).await else {
        panic!("project")
    };
    project
}

pub(crate) async fn stop_and_wait(id: &ThreadId, cx: &mut TestAppContext) {
    stop(id, cx).await;
    wait_for_status(id, ThreadStatus::Idle, cx).await;
}

pub(crate) async fn unarchive(id: &ThreadId, cx: &mut TestAppContext) {
    op(Op::Thread(ThreadOp::Unarchive { id: id.clone() }), cx)
        .await
        .unwrap();
}

pub(crate) async fn thread_list(cx: &mut TestAppContext) -> Vec<Thread> {
    let OpResult::Threads(threads) = op(
        Op::Thread(ThreadOp::List {
            project_id: None,
            archived: None,
            limit: None,
            before: None,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("threads")
    };
    threads
}

pub(crate) fn first_approval(cx: &mut TestAppContext) -> PendingInteractionId {
    cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .unwrap()
            .id
            .clone()
    })
}

pub(crate) async fn answer_approve(approval: PendingInteractionId, cx: &mut TestAppContext) {
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
}

pub(crate) async fn approve_pending(cx: &mut TestAppContext) {
    let approval = first_approval(cx);
    answer_approve(approval, cx).await;
}

pub(crate) async fn screen_with(id: &ThreadId, needle: &str, cx: &mut TestAppContext) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let frame = screen(id, cx).await.unwrap();
        if frame.contains(needle) || std::time::Instant::now() > deadline {
            return frame;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub(crate) async fn wait_for(
    id: &ThreadId,
    want: impl Fn(&[EventKind]) -> bool,
    cx: &mut TestAppContext,
) -> Vec<EventKind> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let kinds = kinds_of(id, cx).await;
        if want(&kinds) {
            return kinds;
        }
        assert!(std::time::Instant::now() < deadline, "events: {kinds:?}");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

// The fake agent writes a file with `fs::write`, which truncates before it writes, so a read that
// starts on `exists()` can see an empty file. Wait until the file holds a JSON value instead.
pub(crate) fn read_json(path: &Path, cx: &mut TestAppContext) -> serde_json::Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(value) = serde_json::from_str(&text)
        {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} never held a JSON value",
            path.display()
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(crate) fn ended(kinds: &[EventKind], outcome: TurnOutcome) -> bool {
    kinds
        .iter()
        .any(|kind| matches!(kind, EventKind::TurnEnded { outcome: got, .. } if *got == outcome))
}

pub(crate) fn agent_said(kinds: &[EventKind]) -> String {
    kinds
        .iter()
        .filter_map(|kind| match kind {
            EventKind::Message {
                role: Role::Agent,
                text,
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

pub(crate) async fn kinds_of(id: &ThreadId, cx: &mut TestAppContext) -> Vec<EventKind> {
    events(id, cx)
        .await
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

pub(crate) fn busy_of(fixture: &Fixture, id: &ThreadId, cx: &mut TestAppContext) -> bool {
    cx.read(|cx| {
        fixture
            .workspace
            .read(cx)
            .thread(id)
            .unwrap()
            .read(cx)
            .busy()
    })
}

pub(crate) async fn finish_quit(
    cx: &mut TestAppContext,
    quitting: super::kg_core::RuntimeTask<Result<()>>,
) {
    // stop_for_quit stops every running program and gives up at its 3s test-clock deadline.
    // A stopped program also needs real time: the terminal's exit waits a 500ms drain on the
    // wall clock, and Windows ConPTY keeps the output open until the pty is closed. Advance the
    // test clock at half real speed, as tests/screen.rs does, so the deadline is real time too.
    let started = std::time::Instant::now();
    while !quitting.is_ready() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(8),
            "the quit did not finish"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(10));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    quitting.await.unwrap();
}

pub(crate) fn assert_quit_leaves_the_turn(kinds: &[EventKind]) {
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| matches!(kind, EventKind::TurnStarted))
            .count(),
        1,
        "{kinds:?}"
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| matches!(kind, EventKind::TurnEnded { .. }))
            .count(),
        0,
        "{kinds:?}"
    );
    assert!(kinds.contains(&EventKind::Stopped), "{kinds:?}");
    assert!(kinds.contains(&EventKind::Idle), "{kinds:?}");
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Failed { .. })),
        "{kinds:?}"
    );
}

// Polls the app until `task` settles, the way a test's own awaits drive it.
pub(crate) fn drive<T>(task: &super::kg_core::RuntimeTask<T>, cx: &mut TestAppContext) {
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        if task.is_ready() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the task never settled");
}

pub(crate) fn ask_options() -> Vec<InteractionOption> {
    [("yes", "Yes"), ("no", "No")]
        .into_iter()
        .map(|(id, label)| InteractionOption {
            id: id.into(),
            label: label.into(),
            description: None,
            role: None,
        })
        .collect()
}

pub(crate) async fn pending(id: &ThreadId, cx: &mut TestAppContext) -> Vec<PendingInteraction> {
    let OpResult::Interactions(pending) =
        op(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("interactions");
    };
    pending
}

#[cfg(unix)]
pub(crate) fn sent_text(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Message {
                role: Role::User,
                text,
                message_id: None,
                attachments,
                ..
            } if attachments.is_empty() => Some(text.as_str()),
            EventKind::Message { .. } => panic!("unexpected message {event:?}"),
            _ => None,
        })
        .collect()
}

pub(crate) fn worktree_run(fixture: &Fixture, title: Option<&str>, base: Option<&str>) -> Op {
    Op::Thread(ThreadOp::Run(Box::new(Run {
        title: title.map(str::to_owned),
        environment: EnvironmentSpec::Worktree {
            base_branch: base.map(str::to_owned),
            branch: None,
        },
        ..fixture.run_thread(program())
    })))
}

impl Fixture {
    pub(crate) async fn personal(cx: &mut TestAppContext) -> Self {
        Self::with_kind(cx, ProjectKind::Personal, |_| {}).await
    }

    pub(crate) fn run_acp(&self, program: &str) -> Op {
        let Op::Thread(ThreadOp::Run(mut run)) = self.run(program) else {
            panic!("a run")
        };
        run.link = Link::Acp;
        Op::Thread(ThreadOp::Run(run))
    }
}

pub(crate) async fn stop(id: &ThreadId, cx: &mut TestAppContext) {
    op(Op::Thread(ThreadOp::Stop { id: id.clone() }), cx)
        .await
        .unwrap();
}

pub(crate) async fn archive(id: &ThreadId, cx: &mut TestAppContext) {
    op(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx)
        .await
        .unwrap();
}

pub(crate) fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .is_ok_and(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .split_whitespace()
                    .any(|word| word == pid.to_string())
            })
    }
}

pub(crate) fn gone(pid: u32) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while alive(pid) {
        if std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    true
}

pub(crate) async fn screen(id: &ThreadId, cx: &mut TestAppContext) -> Result<String> {
    match op(
        Op::Thread(ThreadOp::Screen {
            id: id.clone(),
            scrollback: false,
            lines: None,
            terminal: None,
        }),
        cx,
    )
    .await?
    {
        OpResult::Screen(frame) => Ok(frame),
        other => panic!("{other:?}"),
    }
}
