use std::collections::BTreeMap;
use std::pin::pin;

use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use kg_core::CoreEventSubscription;
use kg_domain::{Op, OpError, OpResult, ThreadId};
use kg_protocol::{AnswerTarget, GridSnapshot, PROTOCOL_VERSION, ServerHello};
use serde_json::Value;

use crate::socket::v1;

pub(super) enum Request {
    Dispatch {
        op: Op,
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
    PersonAnswer {
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
        reply: Sender<Result<OpResult, OpError>>,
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
                "person_answer".into(),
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
                op,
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

    fn answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::PersonAnswer {
            target,
            option_id,
            fields,
            reply,
        })
    }

    fn ui_reply(
        &self,
        _job_id: u64,
        _result: kg_protocol::FrameResult<Value>,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Failed("no ui job is waiting".into()))
    }
}

pub(super) async fn refuse_requests(
    incoming: Receiver<Request>,
    error: OpError,
    cx: &mut gpui::AsyncApp,
) {
    while let Ok(request) = incoming.recv().await {
        match request {
            Request::Dispatch { op, reply, .. } => {
                if matches!(op, Op::Window(kg_domain::WindowOp::Quit)) {
                    let _ = reply.send(Ok(OpResult::Done)).await;
                    cx.update(|cx| cx.quit());
                    return;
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
            Request::PersonAnswer { reply, .. } => {
                let _ = reply.send(Err(error.clone())).await;
            }
        }
    }
}

pub(super) async fn handle_request(request: Request, cx: &mut gpui::AsyncApp) {
    match request {
        Request::Dispatch {
            op,
            requester,
            reply,
        } => {
            let task = cx.update(|cx| kg_core::Workspace::dispatch_for(op, requester, cx));
            cx.spawn(async move |_| {
                let _ = reply.send(task.await).await;
            })
            .detach();
        }
        Request::Snapshot { reply } => {
            let (workspace, pending) = cx.update(|cx| {
                let workspace = kg_core::Workspace::global(cx);
                let workspace = workspace.read(cx);
                (
                    workspace.snapshot(cx),
                    workspace.active_pending_interactions(),
                )
            });
            cx.spawn(async move |_| {
                let pending = pending.await.unwrap_or_default();
                let _ = reply
                    .send(Ok(v1::HostSnapshot { workspace, pending }))
                    .await;
            })
            .detach();
        }
        Request::Subscribe { reply } => {
            let events = cx.update(|cx| kg_core::Workspace::global(cx).read(cx).subscribe_events());
            let _ = reply.send(Ok(events)).await;
        }
        Request::Grid { thread_id, reply } => {
            let grid = cx.update(|cx| {
                let workspace = kg_core::Workspace::global(cx);
                let workspace = workspace.read(cx);
                workspace
                    .grid(&thread_id, None)
                    .map(|grid| GridSnapshot::from(&*grid))
            });
            let _ = reply.send(grid).await;
        }
        Request::PersonAnswer {
            target,
            option_id,
            fields,
            reply,
        } => {
            let task = cx.update(|cx| match target {
                AnswerTarget::Thread {
                    thread_id,
                    interaction_id,
                } => kg_core::Workspace::answer_fields(
                    &thread_id,
                    interaction_id,
                    option_id,
                    fields,
                    cx,
                ),
                AnswerTarget::Standalone { interaction_id } => {
                    kg_core::Workspace::answer_standalone(interaction_id, option_id, cx)
                }
            });
            cx.spawn(async move |_| {
                let _ = reply.send(task.await).await;
            })
            .detach();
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
