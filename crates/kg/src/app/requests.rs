use std::collections::BTreeMap;
use std::pin::pin;

use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use kg_core::{
    Attention, CoreEventSubscription, PreferenceSubscription, Runtime, WorkspaceEvent,
    WorkspaceHandle,
};
use kg_domain::{
    NotifyReason, Op, OpError, OpResult, PendingInteraction, PendingInteractionId, ProjectId,
    ThreadId, Timestamp, WindowOp,
};
use kg_protocol::{GridSnapshot, NotificationEvent, PROTOCOL_VERSION, ServerHello};
use serde_json::Value;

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
    EventSnapshot {
        workspace: bool,
        pending: bool,
        reply: Sender<Result<v1::EventSnapshot, OpError>>,
    },
    Subscribe {
        reply: Sender<Result<CoreEventSubscription, OpError>>,
    },
    SubscribePreferences {
        reply: Sender<Result<PreferenceSubscription, OpError>>,
    },
    Notification {
        event: WorkspaceEvent,
        reply: Sender<Result<Option<NotificationEvent>, OpError>>,
    },
    Grid {
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: Sender<Option<GridSnapshot>>,
    },
    Answer {
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        reply: Sender<Result<OpResult, OpError>>,
    },
    AnswerStandalone {
        interaction_id: PendingInteractionId,
        option_id: String,
        reply: Sender<Result<OpResult, OpError>>,
    },
    CancelQuestion {
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
        reply: Sender<Result<OpResult, OpError>>,
    },
    ApproveSetup {
        project_id: ProjectId,
        hash: String,
        run: bool,
        reply: Sender<Result<OpResult, OpError>>,
    },
}

pub(super) struct AppHost {
    pub(super) requests: Sender<Request>,
    pub(super) host_id: String,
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
            host_id: self.host_id.clone(),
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

    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<v1::EventSnapshot, OpError> {
        self.request(|reply| Request::EventSnapshot {
            workspace,
            pending,
            reply,
        })
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        self.request(|reply| Request::Subscribe { reply })
    }

    fn subscribe_preferences(&self) -> Option<PreferenceSubscription> {
        self.request(|reply| Request::SubscribePreferences { reply })
            .ok()
    }

    fn notification(&self, event: &WorkspaceEvent) -> Result<Option<NotificationEvent>, OpError> {
        self.request(|reply| Request::Notification {
            event: event.clone(),
            reply,
        })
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
        self.grid_terminal(thread_id, None)
    }

    fn grid_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<GridSnapshot> {
        let (reply, replied) = async_channel::bounded(1);
        self.requests
            .send_blocking(Request::Grid {
                thread_id: thread_id.clone(),
                terminal,
                reply,
            })
            .ok()?;
        replied.recv_blocking().ok().flatten()
    }

    fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::Answer {
            thread_id: thread_id.clone(),
            interaction_id,
            option_id,
            fields,
            reply,
        })
    }

    fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::AnswerStandalone {
            interaction_id,
            option_id,
            reply,
        })
    }

    fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::CancelQuestion {
            thread_id: thread_id.clone(),
            interaction_id,
            reply,
        })
    }

    fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: String,
        run: bool,
    ) -> Result<OpResult, OpError> {
        self.request(|reply| Request::ApproveSetup {
            project_id,
            hash,
            run,
            reply,
        })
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
            Request::EventSnapshot { reply, .. } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Subscribe { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::SubscribePreferences { reply } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Notification { reply, .. } => {
                let _ = reply.send(Err(error.clone())).await;
            }
            Request::Grid { reply, .. } => {
                let _ = reply.send(None).await;
            }
            Request::Answer { reply, .. }
            | Request::AnswerStandalone { reply, .. }
            | Request::CancelQuestion { reply, .. }
            | Request::ApproveSetup { reply, .. } => {
                let _ = reply.send(Err(error.clone())).await;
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
    updater: Option<&crate::update::Updater>,
) {
    while let Ok(request) = incoming.recv_blocking() {
        if stop_on_quit
            && let Request::Dispatch { op, reply, .. } = &request
            && matches!(**op, Op::Window(WindowOp::Quit))
        {
            let _ = reply.send_blocking(Ok(OpResult::Done));
            return;
        }
        handle_request(request, workspace, runtime, updater);
    }
}

fn handle_request(
    request: Request,
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    updater: Option<&crate::update::Updater>,
) {
    match request {
        Request::Dispatch {
            op,
            requester,
            reply,
        } => match (*op, updater) {
            (Op::Update(update), Some(updater)) => {
                let updater = updater.clone();
                runtime
                    .spawn(async move {
                        let result = updater.op(update).await;
                        let _ = reply.send(result).await;
                    })
                    .detach();
            }
            (op, _) => {
                let workspace = workspace.clone();
                runtime
                    .spawn(async move {
                        let result = workspace.dispatch_for(op, requester).await;
                        let _ = reply.send(result).await;
                    })
                    .detach();
            }
        },
        Request::Snapshot { reply } => snapshot_request(workspace, runtime, reply),
        Request::EventSnapshot {
            workspace: include_workspace,
            pending: include_pending,
            reply,
        } => event_snapshot_request(
            workspace,
            runtime,
            include_workspace,
            include_pending,
            reply,
        ),
        Request::Subscribe { reply } => {
            let result = workspace
                .read(|workspace, _| workspace.subscribe_events())
                .map_err(|_| workspace_closed());
            let _ = reply.send_blocking(result);
        }
        Request::SubscribePreferences { reply } => {
            let result = workspace
                .read(|_, _| ())
                .map(|()| workspace.subscribe_preferences())
                .map_err(|_| workspace_closed());
            let _ = reply.send_blocking(result);
        }
        Request::Notification { event, reply } => {
            let workspace = workspace.clone();
            runtime
                .spawn(async move {
                    let result = notification_request(&workspace, &event).await;
                    let _ = reply.send(result).await;
                })
                .detach();
        }
        Request::Grid {
            thread_id,
            terminal,
            reply,
        } => {
            let grid = workspace
                .read(|workspace, _| workspace.grid(&thread_id, terminal))
                .ok()
                .flatten()
                .map(|grid| GridSnapshot::from(&*grid));
            let _ = reply.send_blocking(grid);
        }
        request => handle_person_request(request, workspace, runtime),
    }
}

fn handle_person_request(request: Request, workspace: &WorkspaceHandle, runtime: &Runtime) {
    match request {
        Request::Answer {
            thread_id,
            interaction_id,
            option_id,
            fields,
            reply,
        } => spawn_answer(
            runtime,
            workspace.answer_fields(&thread_id, interaction_id, option_id, fields),
            reply,
        ),
        Request::AnswerStandalone {
            interaction_id,
            option_id,
            reply,
        } => spawn_answer(
            runtime,
            workspace.answer_standalone(interaction_id, option_id),
            reply,
        ),
        Request::CancelQuestion {
            thread_id,
            interaction_id,
            reply,
        } => spawn_answer(
            runtime,
            workspace.cancel_question(&thread_id, interaction_id),
            reply,
        ),
        Request::ApproveSetup {
            project_id,
            hash,
            run,
            reply,
        } => {
            let task = workspace.approve_setup(project_id, &hash, run);
            runtime
                .spawn(async move {
                    let result = task.await.map(|()| OpResult::Done);
                    let _ = reply.send(result).await;
                })
                .detach();
        }
        _ => {}
    }
}

fn snapshot_request(
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    reply: Sender<Result<v1::HostSnapshot, OpError>>,
) {
    let snapshot = workspace.read(|workspace, _| workspace.snapshot());
    let standalone = workspace.read(|workspace, _| workspace.standalone_approvals());
    let pending = workspace.read(|workspace, _| workspace.active_pending_interactions());
    let (Ok(snapshot), Ok(standalone), Ok(pending)) = (snapshot, standalone, pending) else {
        let _ = reply.send_blocking(Err(workspace_closed()));
        return;
    };
    runtime
        .spawn(async move {
            let mut pending = pending.await.unwrap_or_default();
            pending.extend(standalone.into_iter().map(pending_from_approval));
            let _ = reply
                .send(Ok(v1::HostSnapshot {
                    workspace: snapshot,
                    pending,
                }))
                .await;
        })
        .detach();
}

fn event_snapshot_request(
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    include_workspace: bool,
    include_pending: bool,
    reply: Sender<Result<v1::EventSnapshot, OpError>>,
) {
    let workspace_snapshot = if include_workspace {
        let Ok(snapshot) = workspace.read(|workspace, _| workspace.snapshot()) else {
            let _ = reply.send_blocking(Err(workspace_closed()));
            return;
        };
        Some(snapshot)
    } else {
        None
    };
    if !include_pending {
        let _ = reply.send_blocking(Ok(v1::EventSnapshot {
            workspace: workspace_snapshot,
            pending: None,
        }));
        return;
    }
    let pending = workspace.read(|workspace, _| workspace.active_pending_interactions());
    let standalone = workspace.read(|workspace, _| workspace.standalone_approvals());
    let (Ok(pending), Ok(standalone)) = (pending, standalone) else {
        let _ = reply.send_blocking(Err(workspace_closed()));
        return;
    };
    runtime
        .spawn(async move {
            let mut pending = pending.await.unwrap_or_default();
            pending.extend(standalone.into_iter().map(pending_from_approval));
            let _ = reply
                .send(Ok(v1::EventSnapshot {
                    workspace: workspace_snapshot,
                    pending: Some(pending),
                }))
                .await;
        })
        .detach();
}

fn spawn_answer(
    runtime: &Runtime,
    task: kg_core::RuntimeTask<Result<OpResult, OpError>>,
    reply: Sender<Result<OpResult, OpError>>,
) {
    runtime
        .spawn(async move {
            let result = task.await;
            let _ = reply.send(result).await;
        })
        .detach();
}

async fn notification_request(
    workspace: &WorkspaceHandle,
    event: &WorkspaceEvent,
) -> Result<Option<NotificationEvent>, OpError> {
    match event {
        WorkspaceEvent::Notice(..) => {
            let Some(Attention::Thread {
                thread_id,
                title,
                reason,
            }) = workspace.attention(event).await?
            else {
                return Ok(None);
            };
            Ok(Some(NotificationEvent {
                thread_id,
                kind: reason_kind(reason).into(),
                title,
                body: String::new(),
                at: now(workspace)?,
            }))
        }
        WorkspaceEvent::Queue(thread_id) => {
            let title = workspace
                .read(|workspace, _| {
                    workspace
                        .thread(thread_id)
                        .map(|thread| thread.record().title.clone())
                })
                .map_err(|_| workspace_closed())?
                .unwrap_or_default();
            Ok(Some(NotificationEvent {
                thread_id: thread_id.clone(),
                kind: "queue".into(),
                title,
                body: String::new(),
                at: now(workspace)?,
            }))
        }
        WorkspaceEvent::AutomationPaused(name, reason) => Ok(Some(NotificationEvent {
            thread_id: ThreadId(String::new()),
            kind: "automation_paused".into(),
            title: name.clone(),
            body: reason.clone(),
            at: now(workspace)?,
        })),
        _ => Ok(None),
    }
}

fn reason_kind(reason: NotifyReason) -> &'static str {
    match reason {
        NotifyReason::TurnEnded => "turn_ended",
        NotifyReason::Asked => "asked",
        NotifyReason::Failed => "failed",
    }
}

fn now(workspace: &WorkspaceHandle) -> Result<Timestamp, OpError> {
    workspace
        .read(|workspace, _| workspace.clock_now())
        .map_err(|_| workspace_closed())
}

fn workspace_closed() -> OpError {
    OpError::Failed("workspace is not open".into())
}

fn pending_from_approval(approval: kg_core::Approval) -> PendingInteraction {
    PendingInteraction {
        id: approval.id,
        thread_id: ThreadId(String::new()),
        title: approval.title,
        options: approval.options,
        fields: None,
        detail: approval.detail,
        other: false,
        created_at: Timestamp(0),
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
#[path = "../socket/v1/requests_test.rs"]
mod tests;
