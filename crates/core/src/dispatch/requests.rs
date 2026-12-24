use kg_domain::{AutomationOp, MessageOrigin, Op, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::workspace::{Request, WorkspaceGlobal, WorkspaceHandle, detached};
use crate::{Requester, Workspace};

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

impl Workspace {
    pub fn rename_once(
        id: ThreadId,
        title: String,
        cx: &mut gpui::App,
    ) -> gpui::Task<Result<OpResult>> {
        let op = Op::Thread(kg_domain::ThreadOp::Rename {
            id: id.clone(),
            title: title.clone(),
        });
        if let Err(error) = kg_domain::check(&op) {
            return gpui::Task::ready(Err(OpError::Invalid(error.to_string())));
        }
        let Some(global) = cx.try_global::<WorkspaceGlobal>() else {
            return gpui::Task::ready(Err(OpError::Failed("workspace is not open".into())));
        };
        let submitted = global.0.read(cx).submit(Request::RenameOnce { id, title });
        cx.spawn(async move |_| submitted.await)
    }
    pub fn dispatch(op: Op, cx: &mut gpui::App) -> gpui::Task<Result<OpResult>> {
        Self::dispatch_for(op, None, cx)
    }
    pub fn dispatch_with_origin(
        op: Op,
        origin: MessageOrigin,
        cx: &mut gpui::App,
    ) -> gpui::Task<Result<OpResult>> {
        Self::dispatch_inner(op, None, Some(origin), cx)
    }
    /// Runs `op` for a socket client. A person-only question it raises goes when the client does.
    pub fn dispatch_for(
        op: Op,
        requester: Option<Requester>,
        cx: &mut gpui::App,
    ) -> gpui::Task<Result<OpResult>> {
        Self::dispatch_inner(op, requester, None, cx)
    }
    fn dispatch_inner(
        op: Op,
        requester: Option<Requester>,
        origin: Option<MessageOrigin>,
        cx: &mut gpui::App,
    ) -> gpui::Task<Result<OpResult>> {
        if let Err(error) = kg_domain::check(&op) {
            return gpui::Task::ready(Err(OpError::Invalid(error.to_string())));
        }
        let Some(global) = cx.try_global::<WorkspaceGlobal>() else {
            return gpui::Task::ready(Err(OpError::Failed("workspace is not open".into())));
        };
        let workspace = global.0.clone();
        let this = workspace.downgrade();
        match op {
            Op::Preference(kg_domain::PreferenceOp::Set { key, .. })
                if requester.is_some()
                    && kg_domain::Slot::ALL
                        .iter()
                        .any(|slot| slot.preference() == key.as_str()) =>
            {
                gpui::Task::ready(Err(OpError::Invalid(format!(
                    "{key} is set in Settings, or with kg plugin use, which asks a person"
                ))))
            }
            Op::Thread(kg_domain::ThreadOp::Rename { id, title }) if requester.is_some() => {
                Self::rename_once(id, title, cx)
            }
            Op::Preview(preview @ kg_domain::PreviewOp::Show { .. }) if requester.is_some() => {
                detached(cx, this, async move |handle| {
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
            ) => cx.spawn(async move |cx| {
                let handle = WorkspaceHandle::new(&this, cx);
                crate::thread::blocking(&handle, op, requester).await
            }),
            Op::Thread(kg_domain::ThreadOp::Search {
                text,
                limit,
                archived,
            }) => cx.spawn(async move |cx| {
                let handle = WorkspaceHandle::new(&this, cx);
                crate::thread::search(&handle, &text, limit, archived).await
            }),
            Op::Thread(kg_domain::ThreadOp::Run(run)) => {
                if let Err(error) = workspace.update(cx, |workspace, _| {
                    workspace.reserve_preparing(&run.project_id)
                }) {
                    return gpui::Task::ready(Err(error));
                }
                detached(cx, this, async move |handle| {
                    crate::thread::run_with_options(&handle, run, requester, origin).await
                })
            }
            Op::Automation(op @ (AutomationOp::Add { .. } | AutomationOp::Update { .. }))
                if requester.is_some()
                    && (matches!(op, AutomationOp::Update { .. })
                        || crate::automation::risky_options(&op)) =>
            {
                detached(cx, this, async move |handle| {
                    crate::dispatch::execute(&handle, Op::Automation(op), requester, None).await
                })
            }
            op if crate::dispatch::serialized(&op) => {
                let submitted = workspace.read(cx).submit(Request::Op(op, origin));
                cx.spawn(async move |_| submitted.await)
            }
            op => detached(cx, this, async move |handle| {
                crate::dispatch::execute(&handle, op, requester, origin).await
            }),
        }
    }
}
