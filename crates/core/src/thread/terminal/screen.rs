use std::time::{Duration, Instant};

use kg_domain::{EventKind, ThreadId, TurnOutcome};
use kg_terminal::Finished;

use crate::workspace::{Request, WorkspaceCx};
use crate::{Workspace, WorkspaceEvent};

use super::host::EXIT_RECHECK;
use super::turn::{Spin, ended_turn, follow, screen_hash, waiting};
use crate::thread::run_state::{Run, Shown};
use crate::workspace::WorkspaceHandle;

const STREAM_TICK: Duration = Duration::from_millis(33);
const DEADLINE_SLACK: Duration = Duration::from_millis(1);

pub(super) async fn persist(
    handle: &WorkspaceHandle,
    keep: Vec<(ThreadId, u64, Finished)>,
) -> bool {
    if keep.is_empty() {
        return false;
    }
    let Ok(runtime) = handle.runtime() else {
        return true;
    };
    let mut failed = false;
    for (id, seq, finished) in keep {
        handle.hold(crate::workspace::Hold::Screen).await;
        let snapshot = runtime.spawn_blocking(move || finished.snapshot()).await;
        let Ok(database) = handle.update(|workspace, _| workspace.database.clone()) else {
            failed = true;
            break;
        };
        let loss = crate::end::Loss::from_kept(snapshot.screen_kept, snapshot.history_dropped);
        let row = kg_store::ScreenRow {
            thread_id: id.clone(),
            started_seq: seq,
            cols: snapshot.cols,
            rows: snapshot.rows,
            replay: snapshot.replay,
            history_dropped: snapshot.history_dropped,
            screen_kept: snapshot.screen_kept,
        };
        match database.call(move |store| store.put_screen(&row)).await {
            Ok(true) => {
                // A closed workspace has nothing to remember it in.
                let _ = handle.update_cx(|workspace, cx| {
                    if remember(workspace, &id, seq, loss) {
                        cx.emit(WorkspaceEvent::Changed);
                    }
                    mark_saved(workspace, &id, seq);
                    workspace.touch();
                });
            }
            Ok(false) => {
                let _ = handle.update(|workspace, _| {
                    mark_saved(workspace, &id, seq);
                    workspace.touch();
                });
            }
            Err(error) => {
                failed = true;
                crate::log::error(format_args!("could not keep the screen: {error}"));
            }
        }
    }
    failed
}

fn mark_saved(workspace: &mut Workspace, id: &ThreadId, seq: u64) {
    if let Some(run) = workspace.runs.get_mut(id)
        && run.started_seq == Some(seq)
    {
        run.saved = true;
    }
}

pub(crate) fn remember(
    workspace: &mut Workspace,
    id: &ThreadId,
    seq: u64,
    loss: Option<crate::end::Loss>,
) -> bool {
    let Some(run) = workspace.runs.get_mut(id) else {
        return false;
    };
    if run.started_seq != Some(seq) {
        return false;
    }
    run.loss = loss;
    true
}
type EndedRun = (ThreadId, kg_terminal::Exit);
type WaitedRun = (ThreadId, Option<(TurnOutcome, Option<String>)>);

#[derive(Default)]
struct Pass {
    started: Vec<ThreadId>,
    waited: Vec<WaitedRun>,
    keep: Vec<(ThreadId, u64, Finished)>,
    ended: Vec<EndedRun>,
    following: bool,
    emitted: bool,
    next: Option<Instant>,
}

impl Pass {
    fn wake_at(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |current| current.min(at)));
    }

    fn run(
        &mut self,
        workspace: &Workspace,
        id: &ThreadId,
        run: &Run,
        now: Instant,
        announce: bool,
        cx: &mut WorkspaceCx<'_, '_>,
    ) {
        let Some(shown) = &run.shown else {
            return;
        };
        let terminal = match shown {
            Shown::Running(terminal) => terminal,
            Shown::Ended(finished) => {
                let follows = if announce {
                    let (changed, follows) = finished.poll();
                    if changed {
                        cx.emit(WorkspaceEvent::Screen(id.clone(), None));
                        self.emitted = true;
                    }
                    follows
                } else {
                    !finished.settled()
                };
                self.following |= follows;
                // `settled` is set only after the reader is joined and the last hold released.
                if finished.settled()
                    && let Some(seq) = run.unsaved()
                {
                    self.following = true;
                    self.keep.push((id.clone(), seq, finished.clone()));
                }
                return;
            }
        };
        self.following = true;
        let changed = if announce {
            let changed = terminal.view().take_changed();
            if changed {
                cx.emit(WorkspaceEvent::Screen(id.clone(), None));
                self.emitted = true;
            }
            changed
        } else {
            false
        };
        let updated = cx.thread_mut(workspace, id, |thread, tcx| {
            let spin = follow(
                thread,
                terminal.title().as_deref(),
                changed,
                || screen_hash(&terminal.view().grid()),
                now,
            );
            if spin.is_some() {
                tcx.notify();
            }
            (spin, thread.turn.deadline())
        });
        if let Some((spin, deadline)) = updated {
            match spin {
                Some(Spin::Opened) => {
                    cx.emit(WorkspaceEvent::Changed);
                    self.started.push(id.clone());
                }
                Some(Spin::Resumed) => cx.emit(WorkspaceEvent::Changed),
                Some(Spin::Closed) => {
                    self.waited.push((id.clone(), ended_turn(workspace, id)));
                }
                None => {}
            }
            if let Some(at) = deadline {
                self.wake_at(at);
            }
        }
        if !run.exiting {
            if let Some(exit) = terminal.exit() {
                self.ended.push((id.clone(), exit));
            } else if terminal.exited() {
                self.wake_at(now + EXIT_RECHECK);
            }
        }
    }
}

fn watch_pass(
    workspace: &mut Workspace,
    last_screen: &mut Option<Instant>,
    cx: &mut WorkspaceCx<'_, '_>,
) -> (Pass, Option<Instant>) {
    #[cfg(any(test, feature = "test"))]
    {
        workspace.watch.ticks += 1;
    }
    let now = workspace.runtime.now();
    let announce = last_screen.is_none_or(|at| now.saturating_duration_since(at) >= STREAM_TICK);
    let mut pass = Pass::default();
    for (id, run) in &workspace.runs {
        pass.run(workspace, id, run, now, announce, cx);
    }
    for (id, _) in &pass.ended {
        workspace.run_mut(id).exiting = true;
    }
    let (extra, extra_changed, recheck) = poll_extras(workspace, cx, announce, now);
    pass.following |= extra;
    pass.emitted |= extra_changed;
    if let Some(at) = recheck {
        pass.wake_at(at);
    }
    let hold = if pass.emitted {
        *last_screen = Some(now);
        None
    } else if !announce {
        last_screen.map(|at| at + STREAM_TICK)
    } else {
        None
    };
    workspace.watching = pass.following;
    (pass, hold)
}

async fn settle(handle: &WorkspaceHandle, pass: Pass) -> bool {
    let Pass {
        started,
        waited,
        keep,
        ended,
        ..
    } = pass;
    for id in started {
        if let Err(error) = handle.events(id, vec![EventKind::TurnStarted]).await {
            crate::log::error(format_args!(
                "could not record that a turn started: {error}"
            ));
        }
    }
    for (id, turn) in waited {
        if let Err(error) = waiting(handle, id, turn).await {
            crate::log::error(format_args!(
                "could not record that a thread is waiting: {error}"
            ));
        }
    }
    let failed = persist(handle, keep).await;
    for (thread_id, exit) in ended {
        let submitted =
            handle.update(|workspace, _| workspace.submit(Request::Exited { thread_id, exit }));
        if let Ok(submitted) = submitted
            && let Err(error) = submitted.await
        {
            crate::log::error(format_args!(
                "could not record how a program ended: {error}"
            ));
        }
    }
    failed
}

fn watch(wake: async_channel::Receiver<()>, cx: &mut WorkspaceCx<'_, '_>) {
    cx.spawn(move |handle| async move {
        let Ok(runtime) = handle.runtime() else {
            return;
        };
        let mut last_screen: Option<Instant> = None;
        loop {
            let Ok((pass, hold_until, idle)) = handle.update_cx(|workspace, cx| {
                let (pass, hold) = watch_pass(workspace, &mut last_screen, cx);
                let idle = !workspace.watching;
                (pass, hold, idle)
            }) else {
                break;
            };
            let worked = !pass.started.is_empty()
                || !pass.waited.is_empty()
                || !pass.keep.is_empty()
                || !pass.ended.is_empty();
            let deadline = pass.next;
            let retry = settle(&handle, pass).await;
            if idle {
                break;
            }
            if worked && !retry {
                continue;
            }
            let retry_at = retry.then(|| runtime.now() + STREAM_TICK);
            let wait_at = [deadline, hold_until, retry_at].into_iter().flatten().min();
            if let Some(at) = wait_at {
                let now = runtime.now();
                let delay = at.saturating_duration_since(now) + DEADLINE_SLACK;
                if !delay.is_zero() {
                    let timer = runtime.timer(delay);
                    let receive = wake.recv();
                    futures::pin_mut!(timer, receive);
                    let _ = futures::future::select(receive, timer).await;
                }
            } else if wake.recv().await.is_err() {
                break;
            }
        }
    });
}

pub(super) fn keep_screen(workspace: &mut Workspace, id: &ThreadId, cx: &mut WorkspaceCx<'_, '_>) {
    let run = workspace.run_mut(id);
    if let Some(Shown::Running(terminal)) = run.shown.take() {
        run.shown = Some(Shown::Ended(terminal.finish()));
    }
    cx.emit(WorkspaceEvent::Screen(id.clone(), None));
    follow_terminals(workspace, cx);
}

pub(crate) fn follow_terminals(workspace: &mut Workspace, cx: &mut WorkspaceCx<'_, '_>) {
    if workspace.watching {
        workspace.watch.wake();
    } else {
        workspace.watching = true;
        let wake = workspace.watch.rx.clone();
        watch(wake, cx);
    }
}

fn after_exit(
    exit: Option<kg_terminal::Exit>,
    exited: bool,
    now: Instant,
) -> (bool, Option<Instant>) {
    match exit {
        Some(_) => (false, None),
        None => (true, exited.then_some(now + EXIT_RECHECK)),
    }
}

fn poll_extras(
    workspace: &mut Workspace,
    cx: &mut WorkspaceCx<'_, '_>,
    announce: bool,
    now: Instant,
) -> (bool, bool, Option<Instant>) {
    let mut closed = false;
    let mut changed = false;
    let mut recheck = None;
    for (id, run) in &mut workspace.runs {
        run.extras.open.retain(|(number, terminal)| {
            if announce && terminal.view().take_changed() {
                cx.emit(WorkspaceEvent::Screen(id.clone(), Some(*number)));
                changed = true;
            }
            let (open, at) = after_exit(terminal.exit(), terminal.exited(), now);
            if let Some(at) = at {
                recheck = Some(recheck.map_or(at, |current: Instant| current.min(at)));
            }
            closed |= !open;
            open
        });
    }
    if closed {
        cx.emit(WorkspaceEvent::Changed);
    }
    let following = workspace
        .runs
        .values()
        .any(|run| !run.extras.open.is_empty());
    (following, changed, recheck)
}

#[cfg(test)]
mod tests {
    use super::after_exit;
    use kg_terminal::Exit;
    use std::time::Instant;

    #[test]
    fn an_extra_program_that_exits_with_its_pty_still_open_rechecks() {
        let now = Instant::now();
        assert_eq!(
            after_exit(None, true, now),
            (true, Some(now + super::EXIT_RECHECK))
        );
        assert_eq!(after_exit(None, false, now), (true, None));
        assert_eq!(after_exit(Some(Exit::Code(0)), true, now), (false, None));
    }
}
