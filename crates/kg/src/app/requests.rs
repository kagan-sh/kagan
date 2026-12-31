use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;

use async_channel::{Receiver, Sender};
use futures::executor::block_on;
use futures::future::{Either, select};
use kg_core::{Attention, CoreEventSubscription, Runtime, WorkspaceEvent, WorkspaceHandle};
use kg_domain::{
    ApprovalDetail, Event, NotifyReason, Op, OpError, OpResult, PendingInteractionId, ProjectId,
    ThreadId, Timestamp, WindowOp,
};
use kg_protocol::{CompactGrid, GridSnapshot, NotificationEvent, PROTOCOL_VERSION, ServerHello};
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
    ReplayEvents {
        thread_id: ThreadId,
        after: u64,
        reply: Sender<Result<Vec<Event>, OpError>>,
    },
    InteractionTitle {
        thread_id: Option<ThreadId>,
        interaction_id: PendingInteractionId,
        reply: Sender<Result<Option<String>, OpError>>,
    },
    InteractionDetail {
        thread_id: Option<ThreadId>,
        interaction_id: PendingInteractionId,
        reply: Sender<Result<Option<ApprovalDetail>, OpError>>,
    },
    CompactGrid {
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: Sender<Option<CompactGrid>>,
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

    fn option_request<T>(&self, build: impl FnOnce(Sender<Option<T>>) -> Request) -> Option<T>
    where
        T: Send + 'static,
    {
        let (reply, replied) = async_channel::bounded(1);
        self.requests.send_blocking(build(reply)).ok()?;
        replied.recv_blocking().ok().flatten()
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
            scope: None,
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

    fn replay_events(&self, thread_id: &ThreadId, after: u64) -> Result<Vec<Event>, OpError> {
        self.request(|reply| Request::ReplayEvents {
            thread_id: thread_id.clone(),
            after,
            reply,
        })
    }

    fn interaction_title(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &PendingInteractionId,
    ) -> Result<Option<String>, OpError> {
        self.request(|reply| Request::InteractionTitle {
            thread_id: thread_id.cloned(),
            interaction_id: interaction_id.clone(),
            reply,
        })
    }

    fn interaction_detail(
        &self,
        thread_id: Option<&ThreadId>,
        interaction_id: &PendingInteractionId,
    ) -> Result<Option<ApprovalDetail>, OpError> {
        self.request(|reply| Request::InteractionDetail {
            thread_id: thread_id.cloned(),
            interaction_id: interaction_id.clone(),
            reply,
        })
    }

    fn compact_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<CompactGrid> {
        self.option_request(|reply| Request::CompactGrid {
            thread_id: thread_id.clone(),
            terminal,
            reply,
        })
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
        remote: bool,
    ) -> Result<OpResult, OpError> {
        let (reply, replied) = async_channel::bounded(1);
        let (questions, asked) = async_channel::unbounded();
        let requester = kg_core::Requester::new(gone.clone()).waiting_on(questions);
        let requester = if remote {
            requester.remote()
        } else {
            requester
        };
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
        self.option_request(|reply| Request::Grid {
            thread_id: thread_id.clone(),
            terminal,
            reply,
        })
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

#[cfg(feature = "desktop")]
async fn reject<T>(reply: Sender<Result<T, OpError>>, error: &OpError) {
    let _ = reply.send(Err(error.clone())).await;
}

#[cfg(feature = "desktop")]
pub(super) async fn refuse_requests(incoming: Receiver<Request>, error: OpError) -> bool {
    while let Ok(request) = incoming.recv().await {
        match request {
            Request::Dispatch { op, reply, .. } => {
                if matches!(*op, Op::Window(WindowOp::Quit)) {
                    let _ = reply.send(Ok(OpResult::Done)).await;
                    return true;
                }
                reject(reply, &error).await;
            }
            Request::Snapshot { reply } => reject(reply, &error).await,
            Request::EventSnapshot { reply, .. } => reject(reply, &error).await,
            Request::Subscribe { reply } => reject(reply, &error).await,
            Request::ReplayEvents { reply, .. } => reject(reply, &error).await,
            Request::InteractionTitle { reply, .. } => reject(reply, &error).await,
            Request::InteractionDetail { reply, .. } => reject(reply, &error).await,
            Request::CompactGrid { reply, .. } => {
                let _ = reply.send(None).await;
            }
            Request::Notification { reply, .. } => reject(reply, &error).await,
            Request::Grid { reply, .. } => {
                let _ = reply.send(None).await;
            }
            Request::Answer { reply, .. }
            | Request::AnswerStandalone { reply, .. }
            | Request::CancelQuestion { reply, .. }
            | Request::ApproveSetup { reply, .. } => reject(reply, &error).await,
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

fn spawn<T: Send + 'static>(
    runtime: &Runtime,
    work: impl Future<Output = T> + Send + 'static,
    reply: Sender<T>,
) {
    runtime
        .spawn(async move {
            let value = work.await;
            let _ = reply.send(value).await;
        })
        .detach();
}

fn reply_result<T: Send + 'static>(reply: &Sender<Result<T, OpError>>, result: Result<T, OpError>) {
    let _ = reply.send_blocking(result);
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
        } => dispatch_request(workspace, runtime, updater, *op, requester, reply),
        Request::Snapshot { reply } => reply_result(&reply, host_snapshot(workspace)),
        Request::EventSnapshot {
            workspace: include_workspace,
            pending: include_pending,
            reply,
        } => reply_result(
            &reply,
            event_snapshot(workspace, include_workspace, include_pending),
        ),
        Request::Subscribe { reply } => reply_result(
            &reply,
            read_workspace(workspace, kg_core::Workspace::subscribe_events),
        ),
        Request::ReplayEvents {
            thread_id,
            after,
            reply,
        } => replay_events(runtime, workspace, thread_id, after, reply),
        Request::InteractionTitle {
            thread_id,
            interaction_id,
            reply,
        } => reply_result(
            &reply,
            read_workspace(workspace, |workspace| {
                workspace.interaction_title(thread_id.as_ref(), &interaction_id)
            }),
        ),
        Request::InteractionDetail {
            thread_id,
            interaction_id,
            reply,
        } => reply_result(
            &reply,
            read_workspace(workspace, |workspace| {
                workspace.interaction_detail(thread_id.as_ref(), &interaction_id)
            }),
        ),
        Request::CompactGrid {
            thread_id,
            terminal,
            reply,
        } => {
            let _ = reply.send_blocking(compact_grid(workspace, &thread_id, terminal));
        }
        Request::Notification { event, reply } => {
            notify(runtime, workspace, event, reply);
        }
        Request::Grid {
            thread_id,
            terminal,
            reply,
        } => {
            let _ = reply.send_blocking(grid_snapshot(workspace, &thread_id, terminal));
        }
        Request::Answer {
            thread_id,
            interaction_id,
            option_id,
            fields,
            reply,
        } => spawn(
            runtime,
            workspace.answer_fields(&thread_id, interaction_id, option_id, fields),
            reply,
        ),
        Request::AnswerStandalone {
            interaction_id,
            option_id,
            reply,
        } => spawn(
            runtime,
            workspace.answer_standalone(interaction_id, option_id),
            reply,
        ),
        Request::CancelQuestion {
            thread_id,
            interaction_id,
            reply,
        } => spawn(
            runtime,
            workspace.cancel_question(&thread_id, interaction_id),
            reply,
        ),
        Request::ApproveSetup {
            project_id,
            hash,
            run,
            reply,
        } => approve_setup(runtime, workspace, project_id, hash, run, reply),
    }
}

fn dispatch_request(
    workspace: &WorkspaceHandle,
    runtime: &Runtime,
    updater: Option<&crate::update::Updater>,
    op: Op,
    requester: Option<kg_core::Requester>,
    reply: Sender<Result<OpResult, OpError>>,
) {
    match (op, updater) {
        (Op::Update(update), Some(updater)) => {
            let updater = updater.clone();
            spawn(runtime, async move { updater.op(update).await }, reply);
        }
        (op, _) => {
            let workspace = workspace.clone();
            spawn(
                runtime,
                async move { workspace.dispatch_for(op, requester).await },
                reply,
            );
        }
    }
}

fn replay_events(
    runtime: &Runtime,
    workspace: &WorkspaceHandle,
    thread_id: ThreadId,
    after: u64,
    reply: Sender<Result<Vec<Event>, OpError>>,
) {
    let workspace = workspace.clone();
    spawn(
        runtime,
        async move { workspace.events_after(&thread_id, after).await },
        reply,
    );
}

fn notify(
    runtime: &Runtime,
    workspace: &WorkspaceHandle,
    event: WorkspaceEvent,
    reply: Sender<Result<Option<NotificationEvent>, OpError>>,
) {
    let workspace = workspace.clone();
    spawn(
        runtime,
        async move { notification(&workspace, &event).await },
        reply,
    );
}

fn approve_setup(
    runtime: &Runtime,
    workspace: &WorkspaceHandle,
    project_id: ProjectId,
    hash: String,
    run: bool,
    reply: Sender<Result<OpResult, OpError>>,
) {
    let workspace = workspace.clone();
    spawn(
        runtime,
        async move {
            workspace
                .approve_setup(project_id, &hash, run)
                .await
                .map(|()| OpResult::Done)
        },
        reply,
    );
}

fn read_workspace<T>(
    workspace: &WorkspaceHandle,
    read: impl FnOnce(&kg_core::Workspace) -> T,
) -> Result<T, OpError> {
    workspace
        .read(|workspace, _| read(workspace))
        .map_err(|_| workspace_closed())
}

fn host_snapshot(workspace: &WorkspaceHandle) -> Result<v1::HostSnapshot, OpError> {
    read_workspace(workspace, |workspace| {
        let snapshot = workspace.snapshot();
        let sections = snapshot.sections.clone();
        let saved_programs = snapshot.saved_programs.clone();
        v1::HostSnapshot {
            workspace: snapshot,
            sections,
            saved_programs,
            thread_runtimes: workspace.thread_runtimes(),
            queued: workspace.queued_messages(),
            pending_interactions: workspace.thread_pending_interactions(),
            standalone_approvals: workspace.standalone_pending_approvals(),
        }
    })
}

fn event_snapshot(
    workspace: &WorkspaceHandle,
    include_workspace: bool,
    include_pending: bool,
) -> Result<v1::EventSnapshot, OpError> {
    read_workspace(workspace, |workspace| {
        let (workspace_snapshot, thread_runtimes, queued) = if include_workspace {
            (
                Some(workspace.snapshot()),
                workspace.thread_runtimes(),
                workspace.queued_messages(),
            )
        } else {
            (None, BTreeMap::new(), BTreeMap::new())
        };
        let pending = include_pending.then(|| {
            let mut pending = workspace.thread_pending_interactions();
            pending.extend(workspace.standalone_pending_approvals());
            pending
        });
        v1::EventSnapshot {
            workspace: workspace_snapshot,
            thread_runtimes,
            queued,
            pending,
        }
    })
}

fn compact_grid(
    workspace: &WorkspaceHandle,
    thread_id: &ThreadId,
    terminal: Option<u32>,
) -> Option<CompactGrid> {
    read_workspace(workspace, |workspace| {
        workspace
            .grid(thread_id, terminal)
            .map(|grid| CompactGrid::from_grid(grid.as_ref()))
    })
    .ok()
    .flatten()
}

fn grid_snapshot(
    workspace: &WorkspaceHandle,
    thread_id: &ThreadId,
    terminal: Option<u32>,
) -> Option<GridSnapshot> {
    read_workspace(workspace, |workspace| workspace.grid(thread_id, terminal))
        .ok()
        .flatten()
        .map(|grid| GridSnapshot::from(&*grid))
}

async fn notification(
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
