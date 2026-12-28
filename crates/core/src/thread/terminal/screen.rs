use std::collections::HashMap;
use std::time::{Duration, Instant};

use kg_domain::{EventKind, ThreadId, TurnOutcome};
use kg_terminal::{ExitState, Finished};

use crate::workspace::{Request, WorkspaceCx};
use crate::{Workspace, WorkspaceEvent};

use super::host::EXIT_RECHECK;
use super::turn::{Spin, follow, screen_hash, waiting};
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
                let _ = handle.update(|workspace, cx| {
                    let remembered = remember(workspace, &id, seq, loss);
                    mark_saved(workspace, &id, seq);
                    if remembered {
                        workspace.changed(cx);
                    } else {
                        workspace.touch();
                    }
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

type ScreenKey = (ThreadId, Option<u32>);

struct ScreenThrottle<'a> {
    last: &'a mut HashMap<ScreenKey, Instant>,
    now: Instant,
    hold: Option<Instant>,
}

impl ScreenThrottle<'_> {
    fn announce(&mut self, key: &ScreenKey) -> bool {
        let Some(&at) = self.last.get(key) else {
            return true;
        };
        let next = at + STREAM_TICK;
        if self.now >= next {
            return true;
        }
        self.hold = Some(self.hold.map_or(next, |current| current.min(next)));
        false
    }

    fn emitted(&mut self, key: ScreenKey) {
        self.last.insert(key, self.now);
    }
}

#[derive(Default)]
struct Pass {
    started: Vec<ThreadId>,
    waited: Vec<WaitedRun>,
    keep: Vec<(ThreadId, u64, Finished)>,
    ended: Vec<EndedRun>,
    following: bool,
    next: Option<Instant>,
}

impl Pass {
    fn wake_at(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |current| current.min(at)));
    }

    fn run(
        &mut self,
        workspace: &mut Workspace,
        id: &ThreadId,
        run: &Run,
        throttle: &mut ScreenThrottle<'_>,
        cx: &mut WorkspaceCx,
    ) {
        let Some(shown) = &run.shown else {
            return;
        };
        let now = throttle.now;
        let key = (id.clone(), None);
        let announce = throttle.announce(&key);
        let terminal = match shown {
            Shown::Running(terminal) => terminal,
            Shown::Ended(finished) => {
                let follows = if announce {
                    let (changed, follows) = finished.poll();
                    if changed {
                        cx.emit(WorkspaceEvent::Screen(id.clone(), None));
                        throttle.emitted(key);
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
                throttle.emitted(key);
            }
            changed
        } else {
            false
        };
        let updated = WorkspaceCx::thread_mut(workspace, id, |thread| {
            let spin = follow(
                thread,
                terminal.title().as_deref(),
                changed,
                || {
                    let grid = terminal.view().grid_arc();
                    screen_hash(&grid)
                },
                now,
            );
            (spin, thread.turn.deadline())
        });
        if let Some((spin, deadline)) = updated {
            match spin {
                Some(Spin::Opened) => {
                    workspace.emit_changed(cx);
                    self.started.push(id.clone());
                }
                Some(Spin::Resumed) => workspace.emit_changed(cx),
                Some(Spin::Closed) => {
                    self.waited
                        .push((id.clone(), super::turn::ended(run.stopping)));
                }
                None => {}
            }
            if let Some(at) = deadline {
                self.wake_at(at);
            }
        }
        if !run.exiting {
            match terminal.poll_exit() {
                ExitState::Exited(exit) => self.ended.push((id.clone(), exit)),
                ExitState::Draining => self.wake_at(now + EXIT_RECHECK),
                ExitState::Running => {}
            }
        }
    }
}

fn watch_pass(
    workspace: &mut Workspace,
    last_screen: &mut HashMap<ScreenKey, Instant>,
    cx: &mut WorkspaceCx,
) -> (Pass, Option<Instant>) {
    #[cfg(any(test, feature = "test"))]
    {
        workspace.watch.ticks += 1;
    }
    let now = workspace.runtime.now();
    let mut pass = Pass::default();
    let runs = std::mem::take(&mut workspace.runs);
    let hold = {
        let mut throttle = ScreenThrottle {
            last: last_screen,
            now,
            hold: None,
        };
        for (id, run) in &runs {
            pass.run(workspace, id, run, &mut throttle, cx);
        }
        workspace.runs = runs;
        for (id, _) in &pass.ended {
            workspace.run_mut(id).exiting = true;
        }
        let (extra, recheck) = poll_extras(workspace, cx, &mut throttle);
        pass.following |= extra;
        if let Some(at) = recheck {
            pass.wake_at(at);
        }
        throttle.hold
    };
    last_screen.retain(|(id, number), _| match workspace.runs.get(id) {
        Some(run) => match number {
            None => run.shown.is_some(),
            Some(number) => run.extras.open.iter().any(|(open, _)| open == number),
        },
        None => false,
    });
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

fn watch(wake: async_channel::Receiver<()>, cx: &mut WorkspaceCx) {
    cx.spawn(move |handle| async move {
        let Ok(runtime) = handle.runtime() else {
            return;
        };
        let mut last_screen: HashMap<ScreenKey, Instant> = HashMap::new();
        loop {
            let Ok((pass, hold_until, idle)) = handle.update(|workspace, cx| {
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

pub(super) fn keep_screen(workspace: &mut Workspace, id: &ThreadId, cx: &mut WorkspaceCx) {
    let run = workspace.run_mut(id);
    if let Some(Shown::Running(terminal)) = run.shown.take() {
        run.shown = Some(Shown::Ended(terminal.finish()));
    }
    cx.emit(WorkspaceEvent::Screen(id.clone(), None));
    follow_terminals(workspace, cx);
}

pub(crate) fn follow_terminals(workspace: &mut Workspace, cx: &mut WorkspaceCx) {
    if workspace.watching {
        workspace.watch.wake();
    } else {
        workspace.watching = true;
        let wake = workspace.watch.rx.clone();
        watch(wake, cx);
    }
}

fn after_exit(exit: ExitState, now: Instant) -> (bool, Option<Instant>) {
    match exit {
        ExitState::Exited(_) => (false, None),
        ExitState::Draining => (true, Some(now + EXIT_RECHECK)),
        ExitState::Running => (true, None),
    }
}

fn poll_extras(
    workspace: &mut Workspace,
    cx: &mut WorkspaceCx,
    throttle: &mut ScreenThrottle<'_>,
) -> (bool, Option<Instant>) {
    let now = throttle.now;
    let mut closed = false;
    let mut recheck: Option<Instant> = None;
    for (id, run) in &mut workspace.runs {
        run.extras.open.retain(|(number, terminal)| {
            let key = (id.clone(), Some(*number));
            if throttle.announce(&key) && terminal.view().take_changed() {
                cx.emit(WorkspaceEvent::Screen(id.clone(), Some(*number)));
                throttle.emitted(key);
            }
            let (open, at) = after_exit(terminal.poll_exit(), now);
            if let Some(at) = at {
                recheck = Some(recheck.map_or(at, |current: Instant| current.min(at)));
            }
            closed |= !open;
            open
        });
    }
    if closed {
        workspace.emit_changed(cx);
    }
    let following = workspace
        .runs
        .values()
        .any(|run| !run.extras.open.is_empty());
    (following, recheck)
}

#[cfg(test)]
mod tests {
    use super::{STREAM_TICK, ScreenThrottle, after_exit};
    use kg_domain::ThreadId;
    use kg_terminal::{Exit, ExitState};
    use std::collections::HashMap;
    use std::time::Instant;

    #[test]
    fn an_extra_program_that_exits_with_its_pty_still_open_rechecks() {
        let now = Instant::now();
        assert_eq!(
            after_exit(ExitState::Draining, now),
            (true, Some(now + super::EXIT_RECHECK))
        );
        assert_eq!(after_exit(ExitState::Running, now), (true, None));
        assert_eq!(
            after_exit(ExitState::Exited(Exit::Code(0)), now),
            (false, None)
        );
    }

    #[test]
    fn one_terminals_stream_rate_does_not_hold_back_another() {
        let start = Instant::now();
        let mut last = HashMap::new();
        let a = (ThreadId("thr_a".into()), None);
        let b = (ThreadId("thr_b".into()), None);
        {
            let mut throttle = ScreenThrottle {
                last: &mut last,
                now: start,
                hold: None,
            };
            assert!(throttle.announce(&a));
            throttle.emitted(a.clone());
        }
        let mut throttle = ScreenThrottle {
            last: &mut last,
            now: start + STREAM_TICK / 2,
            hold: None,
        };
        assert!(!throttle.announce(&a));
        assert!(throttle.announce(&b));
        assert_eq!(throttle.hold, Some(start + STREAM_TICK));
    }
}
