use kg_domain::ThreadId;
use kg_store::ScreenRow;

use crate::common::missing;
use crate::host::database::Result;
use crate::runtime::RuntimeTask;

use super::{Workspace, WorkspaceEvent, WorkspaceHandle};

impl Workspace {
    fn end(&self, id: &ThreadId) -> Option<&crate::end::End> {
        self.runs.get(id)?.end.as_ref()
    }
    #[must_use]
    pub fn end_line(&self, id: &ThreadId) -> Option<String> {
        if self.is_resting(id) {
            return None;
        }
        self.end(id).map(crate::end::End::line)
    }
    /// The chat's own words for how the run ended, when a Stop, an exit, a signal or quit ended it.
    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId) -> Option<String> {
        if self.is_resting(id) {
            return None;
        }
        self.end(id)?.stopped_line()
    }
    #[must_use]
    pub fn screen_note(&self, id: &ThreadId) -> Option<&'static str> {
        self.runs.get(id)?.loss.map(crate::end::Loss::note)
    }
    #[cfg(any(test, feature = "test"))]
    pub fn set_snapshot_bound(&mut self, id: &ThreadId, bound: usize) -> bool {
        let Some(crate::thread::Shown::Running(terminal)) = self.shown(id) else {
            return false;
        };
        terminal.set_snapshot_bound(bound);
        true
    }
    /// A stop or any exit code. A signal, a quit, a failure, or an interrupted start does
    /// not count.
    #[must_use]
    pub fn program_ended(&self, id: &ThreadId) -> bool {
        !self.is_resting(id) && self.end(id).is_some_and(crate::end::End::shows_mark)
    }
    /// A non-zero exit, a signal, a quit, a failure, an interrupted start, or a screen that was
    /// not kept in full.
    #[must_use]
    pub fn recovery(&self, id: &ThreadId) -> bool {
        !self.is_resting(id)
            && (self.screen_note(id).is_some()
                || self.end(id).is_some_and(|end| {
                    !matches!(end, crate::end::End::Stopped | crate::end::End::Exited(0))
                }))
    }
}

impl WorkspaceHandle {
    /// Clones the shown terminal view and builds the newest `cap` bytes of plain text on the
    /// runtime.
    pub fn thread_output(&self, id: &ThreadId, cap: usize) -> RuntimeTask<Result<String>> {
        let (lines, runtime) = match self.read(|workspace, _| {
            (
                workspace.shown(id).map(|shown| shown.view().clone()),
                workspace.runtime.clone(),
            )
        }) {
            Ok(values) => values,
            Err(error) => return RuntimeTask::ready(Err(error)),
        };
        match lines {
            None => RuntimeTask::ready(Err(missing("thread", id))),
            Some(lines) => runtime.spawn_blocking(move || Ok(lines.tail(cap))),
        }
    }
}

pub(super) fn remember(workspace: &mut Workspace, screens: Vec<ScreenRow>) -> Vec<ScreenRow> {
    let mut unshown = Vec::new();
    for screen in screens {
        let run = workspace.runs.entry(screen.thread_id.clone()).or_default();
        run.started_seq = Some(screen.started_seq);
        run.saved = true;
        run.loss = crate::end::Loss::from_kept(screen.screen_kept, screen.history_dropped);
        if screen.screen_kept && run.shown.is_none() {
            unshown.push(screen);
        }
    }
    unshown
}

pub(super) async fn restore_unshown(
    handle: &WorkspaceHandle,
    screens: Vec<ScreenRow>,
) -> Result<()> {
    if screens.is_empty() {
        return Ok(());
    }
    let database = handle.database()?;
    let replays = database
        .call(move |store| {
            let mut replays = Vec::new();
            for screen in screens {
                if let Some(replay) = store.screen_replay(&screen.thread_id)? {
                    replays.push((screen, replay));
                }
            }
            Ok(replays)
        })
        .await?;
    let runtime = handle.runtime()?;
    let restored = runtime
        .spawn_blocking(move || {
            replays
                .into_iter()
                .filter_map(|(screen, replay)| {
                    let finished =
                        kg_terminal::Finished::restore(screen.cols, screen.rows, &replay);
                    if finished.is_none() {
                        crate::log::error(format_args!(
                            "saved screen for {} was outside the bound and was not restored",
                            screen.thread_id
                        ));
                    }
                    Some((screen.thread_id, screen.started_seq, finished?))
                })
                .collect::<Vec<_>>()
        })
        .await;
    handle.update(|workspace, cx| {
        let mut shown = false;
        for (id, started_seq, finished) in restored {
            let Some(run) = workspace.runs.get_mut(&id) else {
                continue;
            };
            if run.shown.is_none() && run.started_seq == Some(started_seq) {
                run.shown = Some(crate::thread::Shown::Ended(finished));
                shown = true;
            }
        }
        if shown {
            cx.emit(WorkspaceEvent::Changed);
        }
    })
}
