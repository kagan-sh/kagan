use futures::FutureExt as _;
use kg_domain::{AutomationOp, MessageOrigin, Op, OpError, OpResult, ProjectId, ThreadId};

use crate::Requester;
use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::{Request, WorkspaceHandle};

struct RemovingProject {
    handle: WorkspaceHandle,
    id: ProjectId,
}

impl RemovingProject {
    pub(crate) fn take(handle: &WorkspaceHandle, id: ProjectId) -> Result<Self> {
        handle.update(|workspace, _| {
            if workspace.preparing_projects.contains_key(&id) {
                return Err(OpError::Invalid(
                    "Stop the programs in this project first.".into(),
                ));
            }
            if !workspace.removing_projects.insert(id.clone()) {
                return Err(OpError::Invalid("this project is being removed".into()));
            }
            Ok(())
        })??;
        Ok(Self {
            handle: handle.clone(),
            id,
        })
    }
}

impl Drop for RemovingProject {
    fn drop(&mut self) {
        let _ = self.handle.update(|workspace, _| {
            workspace.removing_projects.remove(&self.id);
        });
    }
}

pub(crate) async fn contained(
    work: impl std::future::Future<Output = Result<OpResult>>,
) -> Result<OpResult> {
    match std::panic::AssertUnwindSafe(work).catch_unwind().await {
        Ok(result) => result,
        Err(panic) => {
            let message = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".into());
            crate::log::error(format_args!("an operation panicked: {message}"));
            Err(OpError::Failed("the operation failed".into()))
        }
    }
}

pub(crate) fn spawn_remove_project(
    workspace: &WorkspaceHandle,
    id: ProjectId,
    threads: Vec<ThreadId>,
    reply: tokio::sync::oneshot::Sender<Result<OpResult>>,
) {
    match RemovingProject::take(workspace, id.clone()) {
        Ok(claim) => {
            workspace
                .spawn(move |handle| async move {
                    let _claim = claim;
                    let result =
                        contained(crate::project::remove_project(&handle, id, threads)).await;
                    let _ = reply.send(result);
                })
                .detach();
        }
        Err(error) => {
            let _ = reply.send(Err(error));
        }
    }
}

pub(crate) async fn handle(handle: &WorkspaceHandle, request: Request) -> Result<OpResult> {
    match request {
        Request::Op(op, requester, origin) => dispatch_op(handle, op, requester, origin).await,
        Request::Run(prepared) => crate::thread::commit_run(handle, *prepared).await,
        Request::Answer {
            thread_id,
            interaction_id,
            option_id,
            fields,
        } => crate::thread::answer(handle, thread_id, interaction_id, option_id, fields).await,
        Request::AnswerStandalone {
            interaction_id,
            option_id,
        } => handle
            .update(|workspace, cx| workspace.answer_approval(&interaction_id, option_id, cx))?,
        Request::CancelQuestion {
            thread_id,
            interaction_id,
        } => crate::thread::cancel(handle, thread_id, interaction_id).await,
        Request::Sweep => crate::lifecycle::recovery::sweep(handle).await,
        Request::Leftovers => crate::lifecycle::recovery::leftovers(handle).await,
        Request::RemovalDone {
            environment,
            outcome,
            refusal,
        } => {
            crate::environment::finish_removal(handle, environment, outcome, refusal.as_deref())
                .await
        }
        Request::Exited { thread_id, exit } => crate::thread::exited(handle, thread_id, exit).await,
        Request::RenameOnce { id, title } => crate::thread::rename_once(handle, id, title).await,
    }
}

async fn dispatch_op(
    handle: &WorkspaceHandle,
    op: Op,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    match op {
        Op::Thread(kg_domain::ThreadOp::Rename { id, title }) if requester.is_some() => {
            crate::thread::rename_once(handle, id, title).await
        }
        Op::Preview(kg_domain::PreviewOp::Show { thread_id, path }) if requester.is_some() => {
            let op = Op::Preview(kg_domain::PreviewOp::Show {
                thread_id: thread_id.clone(),
                path: path.clone(),
            });
            let result = crate::dispatch::execute(handle, op, requester, None).await?;
            let _ = crate::workspace::drive(
                handle,
                crate::UiJob::Preview {
                    thread: thread_id,
                    path,
                },
            )
            .await;
            Ok(result)
        }
        Op::Thread(
            op @ (kg_domain::ThreadOp::WaitEvent { .. }
            | kg_domain::ThreadOp::Wait { .. }
            | kg_domain::ThreadOp::EditSent { .. }
            | kg_domain::ThreadOp::Continue { .. }),
        ) => crate::thread::blocking(handle, op, requester).await,
        Op::Thread(kg_domain::ThreadOp::Search {
            text,
            limit,
            archived,
        }) => crate::thread::search(handle, &text, limit, archived).await,
        Op::Thread(kg_domain::ThreadOp::Run(run)) => {
            crate::thread::run_with_options(handle, run, requester, origin).await
        }
        Op::Automation(op @ (AutomationOp::Add { .. } | AutomationOp::Update { .. }))
            if requester.is_some()
                && (matches!(op, AutomationOp::Update { .. })
                    || crate::automation::risky_options(&op)) =>
        {
            crate::dispatch::execute(handle, Op::Automation(op), requester, None).await
        }
        op if crate::dispatch::serialized(&op) => {
            crate::dispatch::execute(handle, op, None, origin).await
        }
        op => crate::dispatch::execute(handle, op, requester, origin).await,
    }
}

fn dispatch_inner(
    handle: &WorkspaceHandle,
    op: Op,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> RuntimeTask<Result<OpResult>> {
    if let Err(error) = kg_domain::check(&op) {
        return RuntimeTask::ready(Err(OpError::Invalid(error.to_string())));
    }
    if let Op::Preference(kg_domain::PreferenceOp::Set { key, .. }) = &op
        && requester.is_some()
        && kg_domain::Slot::ALL
            .iter()
            .any(|slot| slot.preference() == key.as_str())
    {
        return RuntimeTask::ready(Err(OpError::Invalid(format!(
            "{key} is set in Settings, or with kg plugin use, which asks a person"
        ))));
    }
    if let Op::Thread(kg_domain::ThreadOp::Run(run)) = &op {
        match handle.update(|workspace, _| workspace.reserve_preparing(&run.project_id)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => return RuntimeTask::ready(Err(error)),
        }
    }
    if !crate::dispatch::inline(&op, requester.as_ref()) {
        return detached(handle, op, requester, origin);
    }
    let submit = handle.submit(Request::Op(op, requester, origin));
    handle.spawn(move |_| submit)
}

fn detached(
    handle: &WorkspaceHandle,
    op: Op,
    requester: Option<Requester>,
    origin: Option<MessageOrigin>,
) -> RuntimeTask<Result<OpResult>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    handle
        .spawn(move |handle| async move {
            let request = Request::Op(op, requester, origin);
            let result = contained(crate::dispatch::handle(&handle, request)).await;
            let _ = send.send(result);
        })
        .detach();
    handle.spawn(move |_| async move {
        receive
            .await
            .map_err(|_| OpError::Failed("workspace closed".into()))?
    })
}

impl WorkspaceHandle {
    pub fn dispatch(&self, op: Op) -> RuntimeTask<Result<OpResult>> {
        dispatch_inner(self, op, None, None)
    }

    pub fn dispatch_for(
        &self,
        op: Op,
        requester: Option<Requester>,
    ) -> RuntimeTask<Result<OpResult>> {
        dispatch_inner(self, op, requester, None)
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
    ) -> RuntimeTask<Result<OpResult>> {
        dispatch_inner(self, op, None, Some(origin))
    }

    pub fn rename_once(&self, id: ThreadId, title: String) -> RuntimeTask<Result<OpResult>> {
        let op = Op::Thread(kg_domain::ThreadOp::Rename {
            id: id.clone(),
            title: title.clone(),
        });
        if let Err(error) = kg_domain::check(&op) {
            return RuntimeTask::ready(Err(OpError::Invalid(error.to_string())));
        }
        let submit = self.submit(Request::RenameOnce { id, title });
        self.spawn(move |_| submit)
    }
}
