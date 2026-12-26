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
    opened: Option<&Receiver<()>>,
) {
    while let Ok(request) = incoming.recv_blocking() {
        if stop_on_quit
            && let Request::Dispatch { op, reply, .. } = &request
            && matches!(**op, Op::Window(WindowOp::Quit))
        {
            let _ = reply.send_blocking(Ok(OpResult::Done));
            return;
        }
        handle_request(request, workspace, runtime, opened);
    }
}

fn handle_request(
    request: Request,
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    opened: Option<&Receiver<()>>,
) {
    match request {
        Request::Dispatch {
            op,
            requester,
            reply,
        } => {
            let workspace = workspace.clone();
            let opened = opened.cloned();
            let waits_for_window = matches!(*op, Op::Open);
            runtime
                .spawn(async move {
                    let result = workspace.dispatch_for(*op, requester).await;
                    if waits_for_window
                        && result.is_ok()
                        && let Some(opened) = opened
                    {
                        let _ = opened.recv().await;
                    }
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
