use std::time::Duration;

use gpui::{App, Task};
use kg_domain::{Op, OpError};

use super::recovery::remember_resume;
use crate::Workspace;
use crate::host::database::Result;

const QUIT_DEADLINE: Duration = Duration::from_secs(3);

impl Workspace {
    pub fn stop_for_quit(cx: &mut App) -> Task<Result<()>> {
        let workspace = Self::global(cx);
        let resume: Vec<_> = workspace
            .read(cx)
            .threads
            .iter()
            .filter(|(_, thread)| thread.read(cx).record.status.live())
            .map(|(id, _)| id.clone())
            .collect();
        let ids: Vec<_> = workspace
            .read(cx)
            .threads
            .iter()
            .filter(|(_, thread)| thread.read(cx).running())
            .map(|(id, _)| id.clone())
            .collect();
        let database = workspace.read(cx).database.clone();
        let runtime = workspace.read(cx).runtime.clone();
        cx.spawn(async move |cx| {
            let deadline = runtime.timer(QUIT_DEADLINE);
            let work = async {
                if !resume.is_empty() {
                    database
                        .call(move |store| remember_resume(store, &resume))
                        .await?;
                }
                let stops: Vec<_> = cx.update(|cx| {
                    workspace.update(cx, |workspace, _| {
                        for id in &ids {
                            workspace.run_mut(id).stopping = Some(crate::thread::StopReason::Quit);
                        }
                    });
                    ids.iter()
                        .map(|id| {
                            Self::dispatch(
                                Op::Thread(kg_domain::ThreadOp::Stop { id: id.clone() }),
                                cx,
                            )
                        })
                        .collect::<Vec<_>>()
                });
                let mut stopped = Ok(());
                for stop in stops {
                    if let Err(error) = stop.await {
                        stopped = Err(error);
                    }
                }
                loop {
                    let done = workspace.read_with(cx, |workspace, cx| {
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
                    });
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
        })
    }
}
