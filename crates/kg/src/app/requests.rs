use std::pin::pin;

use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use kg_core::{CoreEventSubscription, Runtime, WorkspaceHandle};
use kg_domain::{Op, OpError, OpResult, ThreadId, WindowOp};
use kg_protocol::{GridSnapshot, PROTOCOL_VERSION, ServerHello};

use crate::socket::v1;

pub(super) enum Request {
    Dispatch {
        op: Box<Op>,
        requester: Option<kg_core::Requester>,
        reply: Sender<Result<OpResult, OpError>>,
    },
    Snapshot {
        reply: Sender<Result<v1::HostSnapshot, OpError>>,
    },
    Subscribe {
        reply: Sender<Result<CoreEventSubscription, OpError>>,
    },
    Grid {
        thread_id: ThreadId,
        reply: Sender<Option<GridSnapshot>>,
    },
}

pub(super) struct AppHost {
    pub(super) requests: Sender<Request>,
}

impl AppHost {
    fn request<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, OpError>>) -> Request,
    ) -> Result<T, OpError>
    where
        T: Send + 'static,
    {
        let (reply, replied) = async_channel::bounded(1);
        self.requests
            .send_blocking(build(reply))
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?;
        replied
            .recv_blocking()
            .map_err(|_| OpError::Failed("kagan dropped the request".into()))?
    }
}

impl v1::Host for AppHost {
    fn hello(&self) -> ServerHello {
        ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: format!("kagan-{}", std::process::id()),
            version: env!("CARGO_PKG_VERSION").into(),
            capabilities: vec![
                "dispatch".into(),
                "snapshot".into(),
                "subscribe".into(),
                "grid".into(),
            ],
        }
    }

    fn snapshot(&self) -> Result<v1::HostSnapshot, OpError> {
        self.request(|reply| Request::Snapshot { reply })
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        self.request(|reply| Request::Subscribe { reply })
    }

    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
    ) -> Result<OpResult, OpError> {
        let (reply, replied) = async_channel::bounded(1);
        let (questions, asked) = async_channel::unbounded();
        let requester = kg_core::Requester::new(gone.clone()).waiting_on(questions);
        self.requests
            .send_blocking(Request::Dispatch {
                op: Box::new(op),
                requester: Some(requester),
                reply,
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?;
        wait_for_reply(&asked, &replied, waiting)
    }

    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot> {
        let (reply, replied) = async_channel::bounded(1);
        self.requests
            .send_blocking(Request::Grid {
                thread_id: thread_id.clone(),
                reply,
            })
            .ok()?;
        replied.recv_blocking().ok().flatten()
    }
}

pub(super) async fn refuse_requests(incoming: Receiver<Request>, error: OpError) -> bool {
    while let Ok(request) = incoming.recv().await {
        match request {
            Request::Dispatch { op, reply, .. } => {
                if matches!(*op, Op::Window(WindowOp::Quit)) {
                    let _ = reply.send(Ok(OpResult::Done)).await;
                    return true;
                }
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Snapshot { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Subscribe { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Grid { reply, .. } => {
                let _ = reply.send(None).await;
            }
        }
    }
    false
}

pub(super) fn serve_requests(
    incoming: &Receiver<Request>,
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    stop_on_quit: bool,
) {
    while let Ok(request) = incoming.recv_blocking() {
        if stop_on_quit
            && let Request::Dispatch { op, reply, .. } = &request
            && matches!(**op, Op::Window(WindowOp::Quit))
        {
            let _ = reply.send_blocking(Ok(OpResult::Done));
            return;
        }
        handle_request(request, workspace, runtime);
    }
}

fn handle_request(request: Request, workspace: &WorkspaceHandle, runtime: &Runtime) {
    match request {
        Request::Dispatch {
            op,
            requester,
            reply,
        } => {
            let workspace = workspace.clone();
            runtime
                .spawn(async move {
                    let result = workspace.dispatch_for(*op, requester).await;
                    let _ = reply.send(result).await;
                })
                .detach();
        }
        Request::Snapshot { reply } => {
            let snapshot = workspace.read(|workspace, _| workspace.snapshot());
            let pending = workspace.read(|workspace, _| workspace.active_pending_interactions());
            match (snapshot, pending) {
                (Ok(snapshot), Ok(pending)) => {
                    runtime
                        .spawn(async move {
                            let pending = pending.await.unwrap_or_default();
                            let _ = reply
                                .send(Ok(v1::HostSnapshot {
                                    workspace: snapshot,
                                    pending,
                                }))
                                .await;
                        })
                        .detach();
                }
                _ => {
                    let _ =
                        reply.send_blocking(Err(OpError::Failed("workspace is not open".into())));
                }
            }
        }
        Request::Subscribe { reply } => {
            let result = workspace
                .read(|workspace, _| workspace.subscribe_events())
                .map_err(|_| OpError::Failed("workspace is not open".into()));
            let _ = reply.send_blocking(result);
        }
        Request::Grid { thread_id, reply } => {
            let grid = workspace
                .read(|workspace, _| workspace.grid(&thread_id, None))
                .ok()
                .flatten()
                .map(|grid| GridSnapshot::from(&*grid));
            let _ = reply.send_blocking(grid);
        }
    }
}

fn wait_for_reply(
    asked: &Receiver<String>,
    replied: &Receiver<Result<OpResult, OpError>>,
    waiting: &mut dyn FnMut(&str),
) -> Result<OpResult, OpError> {
    let dropped = || OpError::Failed("kagan dropped the request".into());
    block_on(async {
        loop {
            match select(pin!(asked.recv()), pin!(replied.recv())).await {
                Either::Left((Ok(question), _)) => waiting(&question),
                Either::Left((Err(_), _)) => break,
                Either::Right((reply, _)) => return reply.unwrap_or_else(|_| Err(dropped())),
            }
        }
        replied.recv().await.unwrap_or_else(|_| Err(dropped()))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use async_channel::bounded;
    use futures::executor::block_on;
    use kg_core::{
        EventSubscription, Runtime, WorkspaceEvent, WorkspaceHandle, open_workspace, tokio_runtime,
    };
    use kg_domain::{Op, OpError, OpResult, ThreadId, WindowOp};

    use super::{Request, refuse_requests, serve_requests};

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
            serve_requests(&incoming, &handle, &runtime, false);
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
        request(&requests, Request::Subscribe { reply: subscribe });
        request(
            &requests,
            Request::Grid {
                thread_id: ThreadId("t1".into()),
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
            block_on(subscribe_reply.recv()),
            Ok(Err(OpError::Failed(_)))
        ));
        assert_eq!(block_on(grid_reply.recv()), Ok(None));
        assert_eq!(block_on(quit_reply.recv()), Ok(Ok(OpResult::Done)));
    }
}
