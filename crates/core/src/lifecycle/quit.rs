use std::time::Duration;

use kg_domain::{Op, OpError, ThreadOp};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::thread::resting::remember_resume;
use crate::workspace::{Workspace, WorkspaceHandle};

const QUIT_DEADLINE: Duration = Duration::from_secs(3);

pub(crate) async fn stop(handle: &WorkspaceHandle) -> Result<()> {
    let (resume, ids, database, runtime) = handle.update(|workspace, _| {
        workspace.quitting = true;
        let resume = workspace
            .threads
            .iter()
            .filter(|(_, thread)| thread.record.status.live())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        let ids = workspace
            .threads
            .iter()
            .filter(|(_, thread)| thread.running())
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
        let stops: Vec<_> = ids
            .iter()
            .map(|id| handle.dispatch_for(Op::Thread(ThreadOp::Stop { id: id.clone() }), None))
            .collect();
        let mut stopped = Ok(());
        for stop in stops {
            if let Err(error) = stop.await {
                stopped = Err(error);
            }
        }
        loop {
            let done = handle.update(|workspace, _| {
                ids.iter().all(|id| {
                    let running = workspace
                        .threads
                        .get(id)
                        .is_some_and(crate::Thread::running);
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

impl Workspace {
    pub fn quit_abandoned(&mut self) {
        self.quitting = false;
    }
}

impl WorkspaceHandle {
    pub fn stop_for_quit(&self) -> RuntimeTask<Result<()>> {
        self.spawn(|handle| async move { stop(&handle).await })
    }
}
