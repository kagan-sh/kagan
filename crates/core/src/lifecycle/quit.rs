use std::time::Duration;

use kg_domain::{Op, OpError, ThreadOp};

use super::recovery::remember_resume;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

const QUIT_DEADLINE: Duration = Duration::from_secs(3);

pub(crate) async fn stop(handle: &WorkspaceHandle) -> Result<()> {
    let (resume, ids, database, runtime) = handle.update(|workspace, cx| {
        let resume = workspace
            .threads
            .iter()
            .filter(|(_, thread)| thread.read(cx).record.status.live())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        let ids = workspace
            .threads
            .iter()
            .filter(|(_, thread)| thread.read(cx).running())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        (
            resume,
            ids,
            workspace.database.clone(),
            workspace.runtime.clone(),
        )
    })?;
    let deadline = runtime.timer(QUIT_DEADLINE);
    let work = async {
        if !resume.is_empty() {
            database
                .call(move |store| remember_resume(store, &resume))
                .await?;
        }
        handle.update(|workspace, _| {
            for id in &ids {
                workspace.run_mut(id).stopping = Some(crate::thread::StopReason::Quit);
            }
        })?;
        let stops: Vec<_> = handle.app(|cx| {
            ids.iter()
                .map(|id| {
                    crate::Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: id.clone() }), cx)
                })
                .collect()
        });
        let mut stopped = Ok(());
        for stop in stops {
            if let Err(error) = stop.await {
                stopped = Err(error);
            }
        }
        loop {
            let done = handle.update(|workspace, cx| {
                ids.iter().all(|id| {
                    let running = workspace
                        .threads
                        .get(id)
                        .is_some_and(|thread| thread.read(cx).running());
                    !running
                        && workspace
                            .runs
                            .get(id)
                            .is_none_or(|run| run.unsaved().is_none())
                })
            })?;
            if done {
                return stopped;
            }
            runtime.timer(Duration::from_millis(50)).await;
        }
    };
    futures::pin_mut!(work, deadline);
    match futures::future::select(work, deadline).await {
        futures::future::Either::Left((result, _)) => result,
        futures::future::Either::Right(_) => {
            Err(OpError::Failed("timed out stopping programs".into()))
        }
    }
}

impl crate::Workspace {
    pub fn stop_for_quit(cx: &mut gpui::App) -> gpui::Task<Result<()>> {
        let this = Self::global(cx).downgrade();
        cx.spawn(async move |cx| {
            let handle = WorkspaceHandle::new(&this, cx);
            stop(&handle).await
        })
    }
}
