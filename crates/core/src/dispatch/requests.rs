use kg_domain::{AutomationOp, MessageOrigin, Op, OpError, OpResult, ThreadId};

use crate::Requester;
use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::{Request, WorkspaceHandle};

pub(crate) async fn handle(handle: &WorkspaceHandle, request: Request) -> Result<OpResult> {
    match request {
        Request::Op(op, origin) => crate::dispatch::execute(handle, op, None, origin).await,
        Request::RemoveProject { id, threads } => {
            handle.update(|workspace, _| {
                if workspace.preparing_projects.contains_key(&id) {
                    return Err(OpError::Invalid(
                        "Stop the programs in this project first.".into(),
                    ));
                }
                workspace.removing_projects.insert(id.clone());
                Ok(())
            })??;
            let result = crate::project::remove_project(handle, id.clone(), threads).await;
            handle.update(|workspace, _| {
                workspace.removing_projects.remove(&id);
            })?;
            result
        }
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
        } => crate::environment::finish_removal(handle, environment, outcome).await,
        Request::Exited { thread_id, exit } => crate::thread::exited(handle, thread_id, exit).await,
        Request::RenameOnce { id, title } => crate::thread::rename_once(handle, id, title).await,
    }
}

pub(crate) fn dispatch(handle: &WorkspaceHandle, op: Op) -> RuntimeTask<Result<OpResult>> {
    dispatch_inner(handle, op, None, None)
}

pub(crate) fn dispatch_with_origin(
    handle: &WorkspaceHandle,
    op: Op,
    origin: MessageOrigin,
) -> RuntimeTask<Result<OpResult>> {
    dispatch_inner(handle, op, None, Some(origin))
}

/// Runs `op` for a socket client. A person-only question it raises goes when the client does.
pub(crate) fn dispatch_for(
    handle: &WorkspaceHandle,
    op: Op,
    requester: Option<Requester>,
) -> RuntimeTask<Result<OpResult>> {
    dispatch_inner(handle, op, requester, None)
}

pub(crate) fn rename_once(
    handle: &WorkspaceHandle,
    id: ThreadId,
    title: String,
) -> RuntimeTask<Result<OpResult>> {
    let op = Op::Thread(kg_domain::ThreadOp::Rename {
        id: id.clone(),
        title: title.clone(),
    });
    if let Err(error) = kg_domain::check(&op) {
        return RuntimeTask::ready(Err(OpError::Invalid(error.to_string())));
    }
    let submit = handle.submit(Request::RenameOnce { id, title });
    handle.spawn(move |_| submit)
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
    match op {
        Op::Preference(kg_domain::PreferenceOp::Set { key, .. })
            if requester.is_some()
                && kg_domain::Slot::ALL
                    .iter()
                    .any(|slot| slot.preference() == key.as_str()) =>
        {
            RuntimeTask::ready(Err(OpError::Invalid(format!(
                "{key} is set in Settings, or with kg plugin use, which asks a person"
            ))))
        }
        Op::Thread(kg_domain::ThreadOp::Rename { id, title }) if requester.is_some() => {
            rename_once(handle, id, title)
        }
        Op::Preview(preview @ kg_domain::PreviewOp::Show { .. }) if requester.is_some() => {
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                let kg_domain::PreviewOp::Show { thread_id, path } = preview.clone();
                let result =
                    crate::dispatch::execute(&handle, Op::Preview(preview), requester, None)
                        .await?;
                let _ = crate::workspace::drive(
                    &handle,
                    crate::UiJob::Preview {
                        thread: thread_id,
                        path,
                    },
                )
                .await;
                Ok(result)
            })
        }
        Op::Thread(
            op @ (kg_domain::ThreadOp::WaitEvent { .. }
            | kg_domain::ThreadOp::Wait { .. }
            | kg_domain::ThreadOp::EditSent { .. }
            | kg_domain::ThreadOp::Continue { .. }),
        ) => {
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                crate::thread::blocking(&handle, op, requester).await
            })
        }
        Op::Thread(kg_domain::ThreadOp::Search {
            text,
            limit,
            archived,
        }) => {
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                crate::thread::search(&handle, &text, limit, archived).await
            })
        }
        Op::Thread(kg_domain::ThreadOp::Run(run)) => {
            match handle.update(|workspace, _| workspace.reserve_preparing(&run.project_id)) {
                Ok(Ok(())) => {}
                Ok(Err(error)) | Err(error) => return RuntimeTask::ready(Err(error)),
            }
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                crate::thread::run_with_options(&handle, run, requester, origin).await
            })
        }
        Op::Automation(op @ (AutomationOp::Add { .. } | AutomationOp::Update { .. }))
            if requester.is_some()
                && (matches!(op, AutomationOp::Update { .. })
                    || crate::automation::risky_options(&op)) =>
        {
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                crate::dispatch::execute(&handle, Op::Automation(op), requester, None).await
            })
        }
        op if crate::dispatch::serialized(&op) => {
            let submit = handle.submit(Request::Op(op, origin));
            handle.spawn(move |_| submit)
        }
        op => {
            let handle = handle.clone();
            handle.spawn(move |handle| async move {
                crate::dispatch::execute(&handle, op, requester, origin).await
            })
        }
    }
}

impl WorkspaceHandle {
    pub fn dispatch(&self, op: Op) -> RuntimeTask<Result<OpResult>> {
        dispatch(self, op)
    }

    pub fn dispatch_for(
        &self,
        op: Op,
        requester: Option<Requester>,
    ) -> RuntimeTask<Result<OpResult>> {
        dispatch_for(self, op, requester)
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
    ) -> RuntimeTask<Result<OpResult>> {
        dispatch_with_origin(self, op, origin)
    }

    pub fn rename_once(&self, id: ThreadId, title: String) -> RuntimeTask<Result<OpResult>> {
        rename_once(self, id, title)
    }
}
