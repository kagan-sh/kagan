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
    _dir: tempfile::TempDir,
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
    TestWorkspace {
        _dir: dir,
        handle,
        runtime,
    }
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
        if let Some(pending) = snapshot.pending.into_iter().next() {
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
    assert!(snapshot.pending.is_empty());
    let events = host
        .snapshot_for(true, false)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(events.workspace.is_some());
    assert!(events.pending.is_none());
    drop(host);
    worker.join().unwrap_or_else(|error| panic!("{error:?}"));
}
